// One static mesh buffer, a mirrored view for polished floors, and the main view.
const meshVS = `@meshVS@`;

const meshFS = `@meshFS@`;

// Expanding pickup sparks, orbiting dust and light halos, in world space.
const pointVS = `@pointVS@`;
const pointFS = `@pointFS@`;

function renderer(canvas, wasm) {
    const gl = canvas.getContext('webgl2', {alpha:false, antialias:true});
    if (!gl) throw Error('WebGL 2 is required');
    function program(vs, fs, names) {
        const id = gl.createProgram();
        for (const [type, source] of [[gl.VERTEX_SHADER,vs],[gl.FRAGMENT_SHADER,fs]]) {
            const shader = gl.createShader(type);
            gl.shaderSource(shader, source);
            gl.compileShader(shader);
            if (!gl.getShaderParameter(shader,gl.COMPILE_STATUS)) throw Error(gl.getShaderInfoLog(shader));
            gl.attachShader(id,shader);
            gl.deleteShader(shader);
        }
        gl.linkProgram(id);
        if (!gl.getProgramParameter(id,gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(id));
        const uniforms = {id};
        for (const key of names.split(' ')) uniforms[key] = gl.getUniformLocation(id,key);
        return uniforms;
    }
    const mesh = program(meshVS,meshFS,'vp model floorY size eye count energy lights polished reflecting material grain reflection');
    const dust = program(pointVS,pointFS,'vp center scale age tint kind');
    gl.bindBuffer(gl.ARRAY_BUFFER,gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER,new Float32Array(wasm.memory.buffer,wasm.gw_vertices(),wasm.gw_floats()),gl.STATIC_DRAW);
    for (let i=0; i<3; i++) {
        gl.enableVertexAttribArray(i);
        gl.vertexAttribPointer(i,3,gl.FLOAT,false,36,12*i);
    }
    gl.useProgram(mesh.id);
    gl.uniform1i(mesh.grain,1);
    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
    const noise = new Uint8Array(256*256);
    let seed = 42931;
    for (let i=0;i<noise.length;i++) {
        seed = (Math.imul(1664525,seed)+1013904223) >>> 0;
        noise[i] = seed >>> 24;
    }
    gl.texImage2D(gl.TEXTURE_2D,0,gl.R8,256,256,0,gl.RED,gl.UNSIGNED_BYTE,noise);
    gl.generateMipmap(gl.TEXTURE_2D);
    gl.activeTexture(gl.TEXTURE0);
    const fbo = gl.createFramebuffer(), depth = gl.createRenderbuffer(), mirror = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D,mirror);
    gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_S,gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_T,gl.CLAMP_TO_EDGE);
    gl.enable(gl.DEPTH_TEST);
    gl.clearColor(.65,.82,.91,1);
    gl.blendFunc(gl.ONE,gl.ONE);
    let width=0, height=0;
    const at=new Float32Array(128), energy=new Float32Array(96);
    const materials={Matte:0, Stone:1, Metal:2, Glow:3};
    return (f,vp,time,bursts) => {
        // Loss is observable before the browser dispatches webglcontextlost.
        // A pending resize during that gap cannot create attachments.
        if (gl.isContextLost()) return;
        const w=canvas.clientWidth, h=canvas.clientHeight;
        const ratio=Math.min(devicePixelRatio, Math.sqrt(1800000/Math.max(1,w*h)));
        const x=Math.max(1, Math.round(w*ratio)), y=Math.max(1, Math.round(h*ratio));
        const mx=Math.ceil(x/2), my=Math.ceil(y/2);
        if (x!==width || y!==height) {
            canvas.width = width = x;
            canvas.height = height = y;
            gl.bindTexture(gl.TEXTURE_2D,mirror);
            gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA8,mx,my,0,gl.RGBA,gl.UNSIGNED_BYTE,null);
            gl.bindRenderbuffer(gl.RENDERBUFFER,depth);
            gl.renderbufferStorage(gl.RENDERBUFFER,gl.DEPTH_COMPONENT16,mx,my);
            gl.bindFramebuffer(gl.FRAMEBUFFER,fbo);
            gl.framebufferTexture2D(gl.FRAMEBUFFER,gl.COLOR_ATTACHMENT0,gl.TEXTURE_2D,mirror,0);
            gl.framebufferRenderbuffer(gl.FRAMEBUFFER,gl.DEPTH_ATTACHMENT,gl.RENDERBUFFER,depth);
            if (gl.checkFramebufferStatus(gl.FRAMEBUFFER)!==gl.FRAMEBUFFER_COMPLETE) {
                if (gl.isContextLost()) return;
                throw Error('Reflection buffer unavailable');
            }
        }
        gl.useProgram(mesh.id);
        gl.uniformMatrix4fv(mesh.vp,false,vp);
        gl.uniform1f(mesh.floorY,f.mirror ?? 0);
        gl.uniform1i(mesh.polished,f.mirror!==null);
        f.lights.forEach((l,i)=>{
            at.set(l.at,i*4);
            at[i*4+3]=l.range;
            energy.set(l.color,i*3);
        });
        gl.uniform1i(mesh.count,f.lights.length);
        gl.uniform4fv(mesh.lights,at);
        gl.uniform3fv(mesh.energy,energy);
        function pass(reflect) {
            gl.bindTexture(gl.TEXTURE_2D,reflect ? null : mirror);
            gl.bindFramebuffer(gl.FRAMEBUFFER,reflect ? fbo : null);
            gl.viewport(0,0,reflect ? mx : x,reflect ? my : y);
            gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
            gl.uniform2f(mesh.size,reflect ? mx : x,reflect ? my : y);
            gl.uniform1i(mesh.reflecting,reflect);
            gl.uniform3fv(mesh.eye,reflect ? [f.eye[0],2*f.mirror-f.eye[1],f.eye[2]] : f.eye);
            for (const [m,model] of f.draws) {
                gl.uniformMatrix4fv(mesh.model,false,model);
                gl.uniform1i(mesh.material,materials[m.surface]);
                gl.drawArrays(gl.TRIANGLES,m.first,m.count);
            }
        }
        if (f.mirror!==null) pass(true);
        pass(false);
        gl.useProgram(dust.id);
        gl.enable(gl.BLEND);
        gl.depthMask(false);
        gl.uniformMatrix4fv(dust.vp,false,vp);
        gl.uniform1f(dust.scale,y/(2*Math.tan(f.fov/2)));
        function points(p,kind,age,color,count) {
            gl.uniform3fv(dust.center,p);
            gl.uniform1f(dust.age,age);
            gl.uniform3fv(dust.tint,color);
            gl.uniform1i(dust.kind,kind);
            gl.drawArrays(gl.POINTS,0,count);
        }
        for (const l of f.lights) points(l.at,2,0,l.color.map(v=>v*.074),1);
        for (const p of f.motes) points(p,0,time,[.49,1.,1.],88);
        for (const b of bursts) points(b.p,1,time-b.start,[1.,.85,.42],112);
        gl.depthMask(true);
        gl.disable(gl.BLEND);
    };
}
