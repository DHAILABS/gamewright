// A portable executor for Cinema's reflected pipeline plan. No game-specific
// shader code here. Cache compiled pipelines across resizes and tier changes.
// Read a trusted scene built by shader package --web. A game can fetch it once
// and keep the original buffer alive while switching between quality tiers.
export function unpackCinema(buffer) {
    const view = new DataView(buffer);
    if (view.byteLength < 12 || view.getUint32(0) !== 0x47574331)
        throw Error('Unknown Cinema bundle version');
    const uniformBytes = view.getUint32(4, true), size = view.getUint32(8, true);
    let offset = 12 + size;
    if (offset > view.byteLength || !uniformBytes || uniformBytes % 16)
        throw Error('Invalid Cinema header');
    const header = new TextDecoder().decode(new Uint8Array(buffer, 12, size));
    const files = Object.create(null);
    for (const [key, length] of JSON.parse(header)) {
        if (typeof key !== 'string' || key in files || !Number.isSafeInteger(length) ||
            length <= 0 || offset + length > view.byteLength)
            throw Error('Invalid Cinema block');
        files[key] = new Uint8Array(buffer, offset, length);
        offset += length;
    }
    if (offset !== view.byteLength || !files.vertices || !files.indices || !files.full || !files.economy)
        throw Error('Incomplete Cinema scene');
    return {files, uniformBytes};
}

export async function cinema(canvas, files, requested, uniformBytes, fail) {
    const adapter=await navigator.gpu?.requestAdapter({powerPreference:'high-performance'});
    if (!adapter) throw Error('Live play needs WebGPU. You can watch the film here.');
    const device=await adapter.requestDevice();
    device.lost.then(()=>fail('Graphics device lost. Reload to play again.'));
    device.addEventListener('uncapturederror',e=>fail(e.error.message));
    const ctx=canvas.getContext('webgpu'), format=navigator.gpu.getPreferredCanvasFormat();
    const srgb=format+'-srgb', hdr='rgba16float',depth='depth32float';
    ctx.configure({device,format,viewFormats:[srgb]});
    const text=name=>new TextDecoder().decode(files[name]);
    const put=(name,usage)=>{
        const bytes=files[name];
        const data=device.createBuffer({size:bytes.length,usage,mappedAtCreation:true});
        new Uint8Array(data.getMappedRange()).set(bytes);
        data.unmap();
        return data;
    };
    const vertices=put('vertices',GPUBufferUsage.VERTEX),indices=put('indices',GPUBufferUsage.INDEX);
    const uniform=device.createBuffer({size:uniformBytes,usage:GPUBufferUsage.UNIFORM|GPUBufferUsage.COPY_DST});
    const sampler=device.createSampler({magFilter:'linear',minFilter:'linear'});
    const maps=new Map(), cache=new Map();
    const layout={arrayStride:68,attributes:['float32x3','float32x3','float32x2','float32x3','float32x4','uint8x4','unorm8x4'].map(
        (format,i)=>({format,shaderLocation:i,offset:[0,12,24,32,44,60,64][i]}))};
    function image(name,color){
        const key=Number(color)+':'+name;
        if (!maps.has(key)){
            const bytes=files[name];
            const header=new DataView(bytes.buffer,bytes.byteOffset,8);
            const size=[header.getUint32(0,true),header.getUint32(4,true)];
            if(!size[0]||!size[1]||Math.max(...size)>device.limits.maxTextureDimension2D||
                bytes.byteLength!==8+4*size[0]*size[1])throw Error('Invalid image '+name);
            const tex=device.createTexture({format:color?'rgba8unorm-srgb':'rgba8unorm',size,
                usage:GPUTextureUsage.COPY_DST|GPUTextureUsage.TEXTURE_BINDING});
            device.queue.writeTexture({texture:tex},bytes.subarray(8),{bytesPerRow:4*size[0]},size);
            maps.set(key,tex.createView());
        }
        return maps.get(key);
    }
    async function compile(tier){
        if(cache.has(tier))return cache.get(tier);
        const plan=JSON.parse(text(tier));
        if(plan.materials?.length){
            const v=files.vertices;
            if(!v.length||v.length%68)throw Error('Malformed scene geometry');
            const stream=new DataView(v.buffer,v.byteOffset,v.byteLength);
            for(let i=44;i<v.length;i+=68){
                const id=stream.getFloat32(i,true);
                if(!Number.isInteger(id)||id<0||id>=plan.materials.length)throw Error('Invalid material slot '+id);
            }
        }
        const module=device.createShaderModule({code:plan.code});
        const report=await module.getCompilationInfo();
        for(const msg of report.messages)if(msg.type==='error')throw Error(msg.lineNum+' '+msg.message);
        const pipelines=await Promise.all(plan.draws.map(({vs,fs,count,pass})=>{
            const target={format:pass===6?srgb:hdr};
            if(fs==='cutout')target.writeMask=0;
            const over={srcFactor:'one',dstFactor:'one-minus-src-alpha',operation:'add'};
            if(pass===3)target.blend={color:over,alpha:over};
            const opts={layout:'auto',label:fs,vertex:{module,entryPoint:vs,buffers:count?[]:plan.instanced?[layout,{
                    arrayStride:64,stepMode:'instance',attributes:[0,1,2,3].map(i=>({format:i===3?'uint32x4':'float32x4',offset:16*i,shaderLocation:7+i}))
                }]:[layout]},
                fragment:{module,entryPoint:fs,targets:pass===0?[]:(pass===2||pass===7)?[target,target]:[target]}};
            if(pass<=2||pass===7)opts.depthStencil={format:depth,depthWriteEnabled:!count&&fs!=='scene_fs',
                depthCompare:fs==='transfer_fs'?'always':fs==='scene_fs'?'equal':'less-equal'};
            return device.createRenderPipelineAsync(opts);
        }));
        const result={plan,pipelines};
        cache.set(tier,result);
        return result;
    }
    // Shared native/WebGPU sphere test and indirect instance compaction.
    async function district(owned) {
        const pipeline = await device.createComputePipelineAsync({layout:'auto',
            compute:{module:device.createShaderModule({code:text('cull')}),entryPoint:'compact'}});
        function alloc(size,usage) {
            const b=device.createBuffer({size,usage:usage|GPUBufferUsage.COPY_DST});
            owned.push(b);
            return b;
        }
        const stage=alloc(698*16,GPUBufferUsage.UNIFORM), views=alloc(208,GPUBufferUsage.UNIFORM);
        const palettes=alloc(32768*128,GPUBufferUsage.STORAGE);
        let capacity=0, input, visible, commands, group, batches, n;
        function upload(enc, bytes, packet) {
            if (!packet || packet.stage.length!==698) throw Error('Missing Cinema world packet');
            n=packet.instances.length;
            batches=packet.batches;
            const poses=packet.palettes||[];
            if(poses.length>32768) throw Error('Joint budget exceeded');
            if(poses.length)device.queue.writeBuffer(palettes,0,new Float32Array(poses.flat(2)));
            device.queue.writeBuffer(stage,0,new Float32Array(packet.stage.flat()));
            if(!n) return;
            if(n>capacity) {
                for(const b of [input,visible,commands]) if(b) {b.destroy();owned.splice(owned.indexOf(b),1);}
                capacity=2**Math.ceil(Math.log2(n));
                if(capacity*192>device.limits.maxStorageBufferBindingSize) throw Error('World too large');
                input=alloc(capacity*80,GPUBufferUsage.STORAGE);
                visible=alloc(capacity*192,GPUBufferUsage.STORAGE|GPUBufferUsage.VERTEX);
                commands=alloc(capacity*60,GPUBufferUsage.STORAGE|GPUBufferUsage.INDIRECT);
                group=device.createBindGroup({layout:pipeline.getBindGroupLayout(0),
                    entries:[input,visible,commands,views].map((buffer,binding)=>({binding,resource:{buffer}}))});
            }
            const rows=new Float32Array(n*20), keys=new Uint32Array(rows.buffer);
            const args=new Uint32Array(batches.length*15);
            let cursor=0;
            batches.forEach(([first,size,offset,count],j)=>{
                if(cursor!==offset||count<1||first+size>indices.size/4||offset+count>n) throw Error('Bad world batch');
                for(let k=0;k<3;k++)args.set([size,0,first,0,0],5*(k*batches.length+j));
                for(let i=offset;i<offset+count;i++){
                    rows.set(packet.instances[i],i*20);
                    rows.set(packet.bounds[i],i*20+12);
                    const rig=packet.skins?.[i]||0;
                    if(((rig>>>7)&32767)+(rig&127)+(rig>>>22)>poses.length)throw Error('Bad palette');
                    keys.set([j,offset,+packet.hidden[i],rig],i*20+16);
                }
                cursor+=count;
            });
            if(cursor!==n)throw Error('Incomplete world packet');
            const data=new Float32Array(bytes.buffer,bytes.byteOffset,bytes.byteLength/4);
            const v=new Float32Array(52);
            v.set(data.subarray(3112,3128));
            v.set(data.subarray(0,16),16);
            v.set(data.subarray(0,16),32);
            for(let i=0;i<4;i++){
                v[20+i]=-data[4+i];
                v[28+i]+=data[4+i]*2*data[3362];
            }
            new Uint32Array(v.buffer).set([n,batches.length],48);
            device.queue.writeBuffer(input,0,rows);
            device.queue.writeBuffer(commands,0,args);
            device.queue.writeBuffer(views,0,v);
            const p=enc.beginComputePass();
            p.setPipeline(pipeline);p.setBindGroup(0,group);p.dispatchWorkgroups(Math.ceil(n/64));p.end();
        }
        function draw(p,pass) {
            if(!n)return;
            const k=Math.min(pass,2);
            batches.forEach(([, ,offset],i)=>{
                p.setVertexBuffer(1,visible,64*(offset+n*k));
                p.drawIndexedIndirect(commands,20*(i+batches.length*k));
            });
        }
        return {stage,palettes,upload,draw};
    }
    async function prepare(tier,width){
        const {plan,pipelines}=await compile(tier);
        const height=width*9/16;
        canvas.width=width;canvas.height=height;
        const k=plan.economy?4:2;
        const scale=plan.scale??(plan.economy?.7:1);
        const scaled=[Math.floor(width*scale),Math.floor(height*scale)];
        const resolved=plan.compact_history?scaled:[width,height];
        const owned=[];
        function surface(format,size=[width,height]){
            const tex=device.createTexture({format,size,usage:GPUTextureUsage.TEXTURE_BINDING|GPUTextureUsage.RENDER_ATTACHMENT});
            owned.push(tex);return tex.createView();
        }
        const n=plan.economy?768:1536;
        const shadow=surface(depth,[n,n]),reflection=surface(hdr,[width/k,height/k]);
        const depths=[shadow,surface(depth,[width/k,height/k]),surface(depth,scaled)];
        const color=surface(hdr,scaled), motion=surface(hdr,scaled), history=[surface(hdr,resolved),surface(hdr,resolved)];
        const glare=surface(hdr,[resolved[0]/4,resolved[1]/4]);
        const resources=[{buffer:uniform},sampler];
        plan.maps.forEach((pair,i)=>resources[i<8?i+2:i+9]=image(...pair));
        const split=plan.draws.some(draw=>draw.pass===7);
        const opaque=split?[surface(hdr,scaled),surface(hdr,scaled)]:[color,motion];
        resources[23]=device.createSampler({compare:"less-equal"});
        resources[21]=opaque[0];resources[22]=opaque[1];
        resources[10]=shadow;resources[11]=reflection;resources[12]=color;resources[13]=motion;resources[16]=glare;
        const world=plan.instanced?await district(owned):null;
        if(world){resources[24]={buffer:world.stage};resources[25]={buffer:world.palettes};}
        const phases=history.map((target,i)=>{
            resources[14]=history[1-i];resources[15]=target;
            return plan.draws.map(({slots,count,pass},j)=>{
                const pipeline=pipelines[j];
                const group=slots.length&&device.createBindGroup({layout:pipeline.getBindGroupLayout(0),
                    entries:slots.map(binding=>({binding,resource:resources[binding]}))});
                return {pass,draw(p){
                    p.setPipeline(pipeline);if(group)p.setBindGroup(0,group);
                    if(count)p.draw(count);
                    else{
                        p.setVertexBuffer(0,vertices);p.setIndexBuffer(indices,'uint32');
                        if(world)world.draw(p,pass);else p.drawIndexed(indices.size/4);
                    }
                }};
            });
        });
        let phase=0;
        function render(bytes,packet){
            if(bytes.byteLength!==uniformBytes)throw Error('Cinema frame size mismatch');
            device.queue.writeBuffer(uniform,0,bytes);
            const enc=device.createCommandEncoder();
            if(world)world.upload(enc,bytes,packet);
            const passes=[[],[reflection],opaque,[color],[history[phase]],[glare],
                [ctx.getCurrentTexture().createView({format:srgb})]];
            for(const i of [0,1,2,7,3,4,5,6]){
                if(i===7&&!split)continue;
                const views=i===7?[color,motion]:passes[i];
                const p=enc.beginRenderPass({
                    colorAttachments:views.map(view=>({view,loadOp:i===3?'load':'clear',clearValue:[0,0,0,0],storeOp:'store'})),
                    depthStencilAttachment:(i<=2||i===7)?{view:depths[i===7?2:i],depthLoadOp:i===7?'load':'clear',depthStoreOp:'store',depthClearValue:1}:undefined
                });
                for(const cmd of phases[phase])if(cmd.pass===i)cmd.draw(p);
                p.end();
            }
            phase=1-phase;device.queue.submit([enc.finish()]);
            return device.queue.onSubmittedWorkDone();
        }
        return {width,height,tier,render,dispose:()=>owned.forEach(tex=>tex.destroy())};
    }
    const small=adapter.info?.isFallbackAdapter||matchMedia('(max-width:800px)').matches||
        /swiftshader|llvmpipe/i.test(adapter.info?.description||'');
    const tier=requested==='auto'?(small?'economy':'full'):requested;
    let target=await prepare(tier,tier==='full'?1280:small?640:960);
    // Warm material variants and attachment layouts before gameplay. Include
    // queue completion in the trial so CPU-limited adapters also scale down.
    return async (params,packet)=>{
        await target.render(params,packet);
        if(requested==='auto'&&tier==='full'){
            // Use the median after a warm draw so pipeline compilation and one
            // busy frame don't decide the budget. The last tier fits phones.
            for(const [next,width] of [['economy',1280],['economy',960],['economy',640]]){
                const samples=[];
                for(let i=0;i<5;i++){
                    const start=performance.now();
                    await target.render(params,packet);
                    samples.push(performance.now()-start);
                }
                samples.sort((a,b)=>a-b);
                if(samples[2]<14.5)break;
                target.dispose();
                target=await prepare(next,width);
                await target.render(params,packet);
            }
        }
        return target;
    };
}
