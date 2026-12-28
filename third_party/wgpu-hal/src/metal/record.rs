//! Gamewright: record independent HAL command buffers until Queue::submit.
//!
//! wgpu-core records a pass *before* its Pre Pass, then submits them in the
//! opposite order. It can also prepend initialization work at submit time.
//! No sequence of begin/end calls (or debug labels) proves it's safe to append
//! to an earlier MTLCommandBuffer. Keep the commands in Rust until we have the
//! final slice, including any pending writes. Metal barriers record nothing.

use std::{mem, ops::Range, sync::Arc};

#[derive(Default)]
pub(super) struct CommandList {
    pub label: Option<String>,
    pub commands: Vec<Command>,
    // Dynamic offsets and push constants share one allocation per list.
    pub words: Vec<u32>,
}

impl CommandList {
    fn append_words(&mut self, data: &[u32]) -> Range<usize> {
        let start = self.words.len();
        self.words.extend_from_slice(data);
        start..self.words.len()
    }
}

// Own the parts of borrowed descriptors that the Metal encoder uses. Never
// save a reference to a HAL handle, a caller's slice or a temporary label.
pub(super) struct ColorAttachment {
    pub target: metal::Texture,
    pub resolve_target: Option<metal::Texture>,
    pub ops: crate::AttachmentOps,
    pub clear_value: wgt::Color,
}

pub(super) struct DepthStencilAttachment {
    pub target: metal::Texture,
    pub aspects: crate::FormatAspects,
    pub depth_ops: crate::AttachmentOps,
    pub stencil_ops: crate::AttachmentOps,
    pub clear_value: (f32, u32),
}

pub(super) struct TimestampWrites {
    pub query_set: super::QuerySet,
    pub beginning_of_pass_write_index: Option<u32>,
    pub end_of_pass_write_index: Option<u32>,
}

impl TimestampWrites {
    fn new(writes: &crate::PassTimestampWrites<'_, super::QuerySet>) -> Self {
        Self {
            query_set: writes.query_set.clone(),
            beginning_of_pass_write_index: writes.beginning_of_pass_write_index,
            end_of_pass_write_index: writes.end_of_pass_write_index,
        }
    }
}

pub(super) struct RenderPass {
    pub label: Option<String>,
    pub color_attachments: Vec<Option<ColorAttachment>>,
    pub depth_stencil_attachment: Option<DepthStencilAttachment>,
    pub timestamp_writes: Option<TimestampWrites>,
    pub occlusion_query_set: Option<metal::Buffer>,
}

pub(super) struct CopyTexture {
    pub raw: metal::Texture,
    pub format: wgt::TextureFormat,
    pub copy_size: crate::CopyExtent,
}

impl CopyTexture {
    fn new(texture: &super::Texture) -> Self {
        Self {
            raw: texture.raw.to_owned(),
            format: texture.format,
            copy_size: texture.copy_size,
        }
    }
}

pub(super) enum Command {
    ClearBuffer(metal::Buffer, crate::MemoryRange),
    CopyBufferToBuffer(metal::Buffer, metal::Buffer, crate::BufferCopy),
    CopyTextureToTexture(metal::Texture, metal::Texture, Box<[crate::TextureCopy]>),
    CopyBufferToTexture(metal::Buffer, CopyTexture, Box<[crate::BufferTextureCopy]>),
    CopyTextureToBuffer(CopyTexture, metal::Buffer, Box<[crate::BufferTextureCopy]>),
    BeginQuery(super::QuerySet, u32),
    EndQuery(super::QuerySet),
    WriteTimestamp(super::QuerySet, u32),
    ResetQueries(super::QuerySet, Range<u32>),
    CopyQueryResults(super::QuerySet, Range<u32>, metal::Buffer, wgt::BufferAddress),
    BeginRenderPass(Box<RenderPass>),
    EndRenderPass,
    SetBindGroup {
        info: super::BindGroupLayoutInfo,
        index: u32,
        group: Arc<super::BindGroupData>,
        offsets: Range<usize>,
    },
    SetPushConstants {
        infos: super::MultiStageData<Option<super::PushConstantsInfo>>,
        total: u32,
        stages: wgt::ShaderStages,
        offset: u32,
        data: Range<usize>,
    },
    InsertDebugMarker(String),
    BeginDebugMarker(String),
    EndDebugMarker,
    SetRenderPipeline(Arc<super::RenderPipelineData>),
    SetIndexBuffer(metal::Buffer, wgt::BufferAddress, wgt::IndexFormat),
    SetVertexBuffer(u32, metal::Buffer, wgt::BufferAddress, wgt::BufferAddress),
    SetViewport(crate::Rect<f32>, Range<f32>),
    SetScissorRect(crate::Rect<u32>),
    SetStencilReference(u32),
    SetBlendConstants([f32; 4]),
    Draw(u32, u32, u32, u32),
    DrawIndexed(u32, u32, i32, u32, u32),
    DrawIndirect(metal::Buffer, wgt::BufferAddress, u32),
    DrawIndexedIndirect(metal::Buffer, wgt::BufferAddress, u32),
    BeginComputePass(Option<String>, Option<TimestampWrites>),
    EndComputePass,
    SetComputePipeline(Arc<super::ComputePipelineData>),
    Dispatch([u32; 3]),
    DispatchIndirect(metal::Buffer, wgt::BufferAddress),
}

impl super::CommandEncoder {
    fn push(&mut self, command: Command) {
        self.list.commands.push(command);
    }
}

impl crate::CommandEncoder for super::CommandEncoder {
    type A = super::Api;

    unsafe fn begin_encoding(&mut self, label: crate::Label) -> Result<(), crate::DeviceError> {
        self.list.label = label.map(str::to_owned);
        Ok(())
    }

    unsafe fn discard_encoding(&mut self) {
        self.list = CommandList::default();
    }

    unsafe fn end_encoding(&mut self) -> Result<super::CommandBuffer, crate::DeviceError> {
        Ok(super::CommandBuffer {
            shared: Arc::clone(&self.shared),
            list: mem::take(&mut self.list),
        })
    }

    unsafe fn reset_all<I>(&mut self, command_buffers: I)
    where
        I: Iterator<Item = super::CommandBuffer>,
    {
        command_buffers.for_each(drop);
    }

    unsafe fn transition_buffers<'a, T>(&mut self, _barriers: T)
    where
        T: Iterator<Item = crate::BufferBarrier<'a, super::Buffer>>,
    {
    }

    unsafe fn transition_textures<'a, T>(&mut self, _barriers: T)
    where
        T: Iterator<Item = crate::TextureBarrier<'a, super::Texture>>,
    {
    }

    unsafe fn clear_buffer(&mut self, buffer: &super::Buffer, range: crate::MemoryRange) {
        self.push(Command::ClearBuffer(buffer.raw.to_owned(), range));
    }

    unsafe fn copy_buffer_to_buffer<T>(
        &mut self,
        src: &super::Buffer,
        dst: &super::Buffer,
        regions: T,
    ) where
        T: Iterator<Item = crate::BufferCopy>,
    {
        for copy in regions {
            self.push(Command::CopyBufferToBuffer(
                src.raw.to_owned(),
                dst.raw.to_owned(),
                copy,
            ));
        }
    }

    unsafe fn copy_texture_to_texture<T>(
        &mut self,
        src: &super::Texture,
        _src_usage: crate::TextureUses,
        dst: &super::Texture,
        regions: T,
    ) where
        T: Iterator<Item = crate::TextureCopy>,
    {
        // Keep the format view alive through execution even when Metal uses
        // unretained references. HAL command buffers live until completion.
        let target = if src.format != dst.format {
            let raw_format = self.shared.private_caps.map_format(src.format);
            objc::rc::autoreleasepool(|| dst.raw.new_texture_view(raw_format))
        } else {
            dst.raw.to_owned()
        };
        self.push(Command::CopyTextureToTexture(
            src.raw.to_owned(),
            target,
            regions.collect(),
        ));
    }

    unsafe fn copy_buffer_to_texture<T>(
        &mut self,
        src: &super::Buffer,
        dst: &super::Texture,
        regions: T,
    ) where
        T: Iterator<Item = crate::BufferTextureCopy>,
    {
        self.push(Command::CopyBufferToTexture(
            src.raw.to_owned(),
            CopyTexture::new(dst),
            regions.collect(),
        ));
    }

    unsafe fn copy_texture_to_buffer<T>(
        &mut self,
        src: &super::Texture,
        _src_usage: crate::TextureUses,
        dst: &super::Buffer,
        regions: T,
    ) where
        T: Iterator<Item = crate::BufferTextureCopy>,
    {
        self.push(Command::CopyTextureToBuffer(
            CopyTexture::new(src),
            dst.raw.to_owned(),
            regions.collect(),
        ));
    }

    unsafe fn begin_query(&mut self, set: &super::QuerySet, index: u32) {
        self.push(Command::BeginQuery(set.clone(), index));
    }

    unsafe fn end_query(&mut self, set: &super::QuerySet, _index: u32) {
        self.push(Command::EndQuery(set.clone()));
    }

    unsafe fn write_timestamp(&mut self, set: &super::QuerySet, index: u32) {
        self.push(Command::WriteTimestamp(set.clone(), index));
    }

    unsafe fn reset_queries(&mut self, set: &super::QuerySet, range: Range<u32>) {
        self.push(Command::ResetQueries(set.clone(), range));
    }

    unsafe fn copy_query_results(
        &mut self,
        set: &super::QuerySet,
        range: Range<u32>,
        buffer: &super::Buffer,
        offset: wgt::BufferAddress,
        _stride: wgt::BufferSize,
    ) {
        self.push(Command::CopyQueryResults(
            set.clone(),
            range,
            buffer.raw.to_owned(),
            offset,
        ));
    }

    unsafe fn begin_render_pass(
        &mut self,
        desc: &crate::RenderPassDescriptor<super::QuerySet, super::TextureView>,
    ) {
        let color_attachments = desc
            .color_attachments
            .iter()
            .map(|at| {
                at.as_ref().map(|at| ColorAttachment {
                    target: at.target.view.raw.to_owned(),
                    resolve_target: at.resolve_target.as_ref().map(|r| r.view.raw.to_owned()),
                    ops: at.ops,
                    clear_value: at.clear_value,
                })
            })
            .collect();
        let depth_stencil_attachment = desc.depth_stencil_attachment.as_ref().map(|at| {
            DepthStencilAttachment {
                target: at.target.view.raw.to_owned(),
                aspects: at.target.view.aspects,
                depth_ops: at.depth_ops,
                stencil_ops: at.stencil_ops,
                clear_value: at.clear_value,
            }
        });
        self.push(Command::BeginRenderPass(Box::new(RenderPass {
            label: desc.label.map(str::to_owned),
            color_attachments,
            depth_stencil_attachment,
            timestamp_writes: desc.timestamp_writes.as_ref().map(TimestampWrites::new),
            occlusion_query_set: desc.occlusion_query_set.map(|set| set.raw_buffer.to_owned()),
        })));
    }

    unsafe fn end_render_pass(&mut self) {
        self.push(Command::EndRenderPass);
    }

    unsafe fn set_bind_group(
        &mut self,
        layout: &super::PipelineLayout,
        group_index: u32,
        group: &super::BindGroup,
        dynamic_offsets: &[wgt::DynamicOffset],
    ) {
        let offsets = self.list.append_words(dynamic_offsets);
        self.push(Command::SetBindGroup {
            info: layout.bind_group_infos[group_index as usize].clone(),
            index: group_index,
            group: Arc::clone(&group.0),
            offsets,
        });
    }

    unsafe fn set_push_constants(
        &mut self,
        layout: &super::PipelineLayout,
        stages: wgt::ShaderStages,
        offset_bytes: u32,
        data: &[u32],
    ) {
        let data = self.list.append_words(data);
        self.push(Command::SetPushConstants {
            infos: layout.push_constants_infos.clone(),
            total: layout.total_push_constants,
            stages,
            offset: offset_bytes,
            data,
        });
    }

    unsafe fn insert_debug_marker(&mut self, label: &str) {
        self.push(Command::InsertDebugMarker(label.to_owned()));
    }

    unsafe fn begin_debug_marker(&mut self, group_label: &str) {
        self.push(Command::BeginDebugMarker(group_label.to_owned()));
    }

    unsafe fn end_debug_marker(&mut self) {
        self.push(Command::EndDebugMarker);
    }

    unsafe fn set_render_pipeline(&mut self, pipeline: &super::RenderPipeline) {
        self.push(Command::SetRenderPipeline(Arc::clone(&pipeline.0)));
    }

    unsafe fn set_index_buffer<'a>(
        &mut self,
        binding: crate::BufferBinding<'a, super::Buffer>,
        format: wgt::IndexFormat,
    ) {
        self.push(Command::SetIndexBuffer(
            binding.buffer.raw.to_owned(),
            binding.offset,
            format,
        ));
    }

    unsafe fn set_vertex_buffer<'a>(
        &mut self,
        index: u32,
        binding: crate::BufferBinding<'a, super::Buffer>,
    ) {
        self.push(Command::SetVertexBuffer(
            index,
            binding.buffer.raw.to_owned(),
            binding.offset,
            binding.resolve_size(),
        ));
    }

    unsafe fn set_viewport(&mut self, rect: &crate::Rect<f32>, depth_range: Range<f32>) {
        self.push(Command::SetViewport(rect.clone(), depth_range));
    }

    unsafe fn set_scissor_rect(&mut self, rect: &crate::Rect<u32>) {
        self.push(Command::SetScissorRect(rect.clone()));
    }

    unsafe fn set_stencil_reference(&mut self, value: u32) {
        self.push(Command::SetStencilReference(value));
    }

    unsafe fn set_blend_constants(&mut self, color: &[f32; 4]) {
        self.push(Command::SetBlendConstants(*color));
    }

    unsafe fn draw(
        &mut self,
        first_vertex: u32,
        vertex_count: u32,
        first_instance: u32,
        instance_count: u32,
    ) {
        self.push(Command::Draw(
            first_vertex,
            vertex_count,
            first_instance,
            instance_count,
        ));
    }

    unsafe fn draw_indexed(
        &mut self,
        first_index: u32,
        index_count: u32,
        base_vertex: i32,
        first_instance: u32,
        instance_count: u32,
    ) {
        self.push(Command::DrawIndexed(
            first_index,
            index_count,
            base_vertex,
            first_instance,
            instance_count,
        ));
    }

    unsafe fn draw_indirect(
        &mut self,
        buffer: &super::Buffer,
        offset: wgt::BufferAddress,
        draw_count: u32,
    ) {
        self.push(Command::DrawIndirect(
            buffer.raw.to_owned(),
            offset,
            draw_count,
        ));
    }

    unsafe fn draw_indexed_indirect(
        &mut self,
        buffer: &super::Buffer,
        offset: wgt::BufferAddress,
        draw_count: u32,
    ) {
        self.push(Command::DrawIndexedIndirect(
            buffer.raw.to_owned(),
            offset,
            draw_count,
        ));
    }

    unsafe fn draw_indirect_count(
        &mut self,
        _buffer: &super::Buffer,
        _offset: wgt::BufferAddress,
        _count_buffer: &super::Buffer,
        _count_offset: wgt::BufferAddress,
        _max_count: u32,
    ) {
        //TODO
    }

    unsafe fn draw_indexed_indirect_count(
        &mut self,
        _buffer: &super::Buffer,
        _offset: wgt::BufferAddress,
        _count_buffer: &super::Buffer,
        _count_offset: wgt::BufferAddress,
        _max_count: u32,
    ) {
        //TODO
    }

    unsafe fn begin_compute_pass(&mut self, desc: &crate::ComputePassDescriptor<super::QuerySet>) {
        self.push(Command::BeginComputePass(
            desc.label.map(str::to_owned),
            desc.timestamp_writes.as_ref().map(TimestampWrites::new),
        ));
    }

    unsafe fn end_compute_pass(&mut self) {
        self.push(Command::EndComputePass);
    }

    unsafe fn set_compute_pipeline(&mut self, pipeline: &super::ComputePipeline) {
        self.push(Command::SetComputePipeline(Arc::clone(&pipeline.0)));
    }

    unsafe fn dispatch(&mut self, count: [u32; 3]) {
        self.push(Command::Dispatch(count));
    }

    unsafe fn dispatch_indirect(&mut self, buffer: &super::Buffer, offset: wgt::BufferAddress) {
        self.push(Command::DispatchIndirect(buffer.raw.to_owned(), offset));
    }

    unsafe fn build_acceleration_structures<'a, T>(
        &mut self,
        _descriptor_count: u32,
        _descriptors: T,
    ) where
        super::Api: 'a,
        T: IntoIterator<
            Item = crate::BuildAccelerationStructureDescriptor<
                'a,
                super::Buffer,
                super::AccelerationStructure,
            >,
        >,
    {
        unimplemented!()
    }

    unsafe fn place_acceleration_structure_barrier(
        &mut self,
        _barriers: crate::AccelerationStructureBarrier,
    ) {
        unimplemented!()
    }
}
