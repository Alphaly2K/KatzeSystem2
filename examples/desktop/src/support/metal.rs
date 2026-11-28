//! macOS Metal 最终帧绘制。画布仍由运行时维护，设备仅上传变更面块。

use ::metal::*;
use katze_system2::{
    Error, Result,
    host::graphics::{
        CanvasTileVersion, DrawCommand, DrawList, FrameCanvas, FrameTexture, GraphicsBackend, Rect,
        Surface, TextureAddress, TextureFilter, TextureSource,
    },
};
use std::{collections::BTreeMap, sync::Arc};

#[repr(C)]
#[derive(Clone, Copy)]
struct Vertex {
    position: [f32; 4],
    color: [f32; 4],
    uv: [f32; 2],
    padding: [f32; 2],
    uv_plane: [f32; 4],
    uv_gradient: [f32; 4],
}

struct Tile {
    texture: Texture,
    version: Option<CanvasTileVersion>,
    mips_ready: bool,
}

struct ImageTexture {
    texture: Texture,
    mips_ready: bool,
    // 保留来源分配，避免后续图像复用同一地址时误命中缓存。
    _source: Arc<Surface>,
}

/// 呈现会清空最终帧，并按面块版本更新纹理。
/// 宿主应为每帧提供 Objective-C autorelease pool。
pub struct Renderer {
    device: Device,
    queue: CommandQueue,
    pipelines: Vec<RenderPipelineState>,
    present_pipeline: RenderPipelineState,
    present_scene: Option<Texture>,
    samplers: [SamplerState; 12],
    white: Texture,
    tiles: Vec<Option<Tile>>,
    images: BTreeMap<usize, ImageTexture>,
    vertices: Vec<Vertex>,
    buffer: Option<Buffer>,
    previous: Option<CommandBuffer>,
    offscreen: Option<Texture>,
}

impl Renderer {
    pub fn new() -> Result<Self> {
        let device =
            Device::system_default().ok_or_else(|| Error::new(0, "没有可用的 Metal 设备"))?;
        let library = device
            .new_library_with_source(include_str!("frame.metal"), &CompileOptions::new())
            .map_err(|error| Error::new(0, format!("Metal 着色器：{error}")))?;
        let descriptor = RenderPipelineDescriptor::new();
        let vertex = library
            .get_function("frame_vertex", None)
            .map_err(|e| Error::new(0, e))?;
        let fragment = library
            .get_function("frame_fragment", None)
            .map_err(|e| Error::new(0, e))?;
        descriptor.set_vertex_function(Some(&vertex));
        descriptor.set_fragment_function(Some(&fragment));
        let color = descriptor.color_attachments().object_at(0).unwrap();
        color.set_pixel_format(MTLPixelFormat::BGRA8Unorm);
        color.set_blending_enabled(true);
        let mut pipelines = Vec::with_capacity(6);
        for (source, destination) in [
            (
                MTLBlendFactor::SourceAlpha,
                MTLBlendFactor::OneMinusSourceAlpha,
            ),
            (MTLBlendFactor::SourceAlpha, MTLBlendFactor::One),
            (MTLBlendFactor::One, MTLBlendFactor::OneMinusSourceAlpha),
            (MTLBlendFactor::Zero, MTLBlendFactor::SourceColor),
            (
                MTLBlendFactor::OneMinusDestinationColor,
                MTLBlendFactor::Zero,
            ),
            (MTLBlendFactor::DestinationColor, MTLBlendFactor::One),
        ] {
            color.set_source_rgb_blend_factor(source);
            color.set_source_alpha_blend_factor(alpha_factor(source));
            color.set_destination_rgb_blend_factor(destination);
            color.set_destination_alpha_blend_factor(alpha_factor(destination));
            pipelines.push(
                device
                    .new_render_pipeline_state(&descriptor)
                    .map_err(|e| Error::new(0, e))?,
            );
        }
        let present_vertex = library
            .get_function("present_vertex", None)
            .map_err(|error| Error::new(0, error))?;
        let present_fragment = library
            .get_function("present_antialias", None)
            .map_err(|error| Error::new(0, error))?;
        descriptor.set_vertex_function(Some(&present_vertex));
        descriptor.set_fragment_function(Some(&present_fragment));
        color.set_blending_enabled(false);
        let present_pipeline = device
            .new_render_pipeline_state(&descriptor)
            .map_err(|error| Error::new(0, error))?;
        let samplers = std::array::from_fn(|index| {
            let descriptor = SamplerDescriptor::new();
            let mipmapped = index >= 8;
            let address_index = if mipmapped { index - 8 } else { index >> 1 };
            let filter = if !mipmapped && index & 1 == 0 {
                MTLSamplerMinMagFilter::Nearest
            } else {
                MTLSamplerMinMagFilter::Linear
            };
            let modes = [
                MTLSamplerAddressMode::MirrorRepeat,
                MTLSamplerAddressMode::Repeat,
            ];
            descriptor.set_min_filter(filter);
            descriptor.set_mag_filter(filter);
            if mipmapped {
                descriptor.set_mip_filter(MTLSamplerMipFilter::Linear);
                descriptor.set_max_anisotropy(4);
            }
            descriptor.set_address_mode_s(modes[address_index & 1]);
            descriptor.set_address_mode_t(modes[(address_index >> 1) & 1]);
            device.new_sampler(&descriptor)
        });
        let white = texture(&device, [1, 1], MTLTextureUsage::ShaderRead);
        white.replace_region(region([1, 1]), 0, [255u8; 4].as_ptr().cast(), 4);
        let queue = device.new_command_queue();
        Ok(Self {
            device,
            queue,
            pipelines,
            present_pipeline,
            present_scene: None,
            samplers,
            white,
            tiles: Vec::new(),
            images: BTreeMap::new(),
            vertices: Vec::new(),
            buffer: None,
            previous: None,
            offscreen: None,
        })
    }

    pub fn device_name(&self) -> &str {
        self.device.name()
    }

    /// Configure a presentation layer owned by the window host.
    pub fn configure_layer(&self, layer: &MetalLayerRef) {
        layer.set_device(&self.device);
        layer.set_pixel_format(MTLPixelFormat::BGRA8Unorm);
        layer.set_display_sync_enabled(true);
    }

    #[allow(dead_code)] // The offscreen checker exercises explicit invalidation.
    pub fn invalidate_canvas(&mut self) {
        self.tiles.clear();
    }

    /// 等待上一帧结束，确保下一次上传不会改写 GPU 仍在使用的资源。
    pub fn wait(&mut self) -> Result<()> {
        if let Some(command) = self.previous.take() {
            command.wait_until_completed();
            if command.status() == MTLCommandBufferStatus::Error {
                self.tiles.clear();
                self.images.clear();
                return Err(Error::new(0, "Metal 帧执行失败"));
            }
        }
        Ok(())
    }

    /// 直接绘制至窗口交换链；窗口不可呈现时返回 false，保留画布更新标记。
    pub fn present(
        &mut self,
        layer: &MetalLayerRef,
        triangles: &[DrawCommand],
        canvas: &mut FrameCanvas<'_>,
        size: [u32; 2],
        filter: TextureFilter,
    ) -> Result<bool> {
        validate_size(size)?;
        let mut drawable_size = layer.drawable_size();
        drawable_size.width = f64::from(size[0]);
        drawable_size.height = f64::from(size[1]);
        layer.set_drawable_size(drawable_size);
        let Some(drawable) = layer.next_drawable() else {
            return Ok(false);
        };
        self.prepare(triangles, canvas, size, filter, true)?;
        let command = self.queue.new_command_buffer().to_owned();
        self.encode_presentation(
            &command,
            drawable.texture(),
            triangles,
            canvas,
            filter,
            size,
        );
        command.present_drawable(drawable);
        command.commit();
        self.previous = Some(command);
        Ok(true)
    }

    /// 离屏绘制与 BGRA 读回，供画面捕获使用。
    pub fn render_offscreen(
        &mut self,
        triangles: &[DrawCommand],
        canvas: &mut FrameCanvas<'_>,
        size: [u32; 2],
        filter: TextureFilter,
    ) -> Result<Surface> {
        validate_size(size)?;
        let mut surface = Surface::new(size)?;
        self.prepare(triangles, canvas, size, filter, false)?;
        if self.offscreen.as_ref().is_none_or(|target| {
            target.width() != u64::from(size[0]) || target.height() != u64::from(size[1])
        }) {
            self.offscreen = Some(texture(&self.device, size, MTLTextureUsage::RenderTarget));
        }
        let target = self.offscreen.as_deref().unwrap();
        let command = self.queue.new_command_buffer();
        self.encode(command, target, triangles, canvas, filter, size, false);
        if target.storage_mode() == MTLStorageMode::Managed {
            let blit = command.new_blit_command_encoder();
            blit.synchronize_resource(target);
            blit.end_encoding();
        }
        command.commit();
        self.previous = Some(command.to_owned());
        self.wait()?;
        self.offscreen.as_deref().unwrap().get_bytes(
            surface.pixels_mut().as_mut_ptr().cast(),
            u64::from(size[0]) * 4,
            region(size),
            0,
        );
        Ok(surface)
    }

    pub fn device(&self) -> &DeviceRef {
        &self.device
    }

    /// Submit a frame to a host-owned texture and wait before handing it to
    /// another presenter. The texture extent may differ from the game extent.
    pub fn render_to_texture(
        &mut self,
        list: &DrawList,
        canvas: &mut FrameCanvas<'_>,
        size: [u32; 2],
        target: &TextureRef,
    ) -> Result<()> {
        validate_size(size)?;
        self.prepare(&list.commands, canvas, size, list.filter, true)?;
        let command = self.queue.new_command_buffer().to_owned();
        self.encode_presentation(&command, target, &list.commands, canvas, list.filter, size);
        command.commit();
        self.previous = Some(command);
        self.wait()
    }

    fn encode_presentation(
        &mut self,
        command: &CommandBufferRef,
        target: &TextureRef,
        triangles: &[DrawCommand],
        canvas: &FrameCanvas<'_>,
        filter: TextureFilter,
        size: [u32; 2],
    ) {
        if self.present_scene.as_ref().is_none_or(|scene| {
            scene.width() != target.width() || scene.height() != target.height()
        }) {
            let descriptor = TextureDescriptor::new();
            descriptor.set_width(target.width());
            descriptor.set_height(target.height());
            descriptor.set_pixel_format(MTLPixelFormat::BGRA8Unorm);
            descriptor.set_storage_mode(MTLStorageMode::Private);
            descriptor.set_usage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
            self.present_scene = Some(self.device.new_texture(&descriptor));
        }
        self.prepare_mipmaps(command, triangles);
        let scene = self.present_scene.as_deref().unwrap();
        self.encode(command, scene, triangles, canvas, filter, size, true);

        let descriptor = RenderPassDescriptor::new();
        let color = descriptor.color_attachments().object_at(0).unwrap();
        color.set_texture(Some(target));
        color.set_load_action(MTLLoadAction::DontCare);
        color.set_store_action(MTLStoreAction::Store);
        let encoder = command.new_render_command_encoder(descriptor);
        encoder.set_render_pipeline_state(&self.present_pipeline);
        encoder.set_fragment_texture(0, Some(scene));
        encoder.draw_primitives(MTLPrimitiveType::Triangle, 0, 3);
        encoder.end_encoding();
    }

    fn prepare(
        &mut self,
        triangles: &[DrawCommand],
        canvas: &mut FrameCanvas<'_>,
        size: [u32; 2],
        filter: TextureFilter,
        presenting: bool,
    ) -> Result<()> {
        self.wait()?;
        self.vertices.clear();
        for triangle in triangles {
            let textured = triangle
                .texture
                .as_ref()
                .is_some_and(|t| canvas.texture(&t.source).is_some());
            let interpolate = !triangle.is_culled()
                && (textured
                    || triangle
                        .vertices
                        .iter()
                        .any(|v| v.color != triangle.vertices[0].color || v.rhw < 0.));
            if interpolate && triangle.vertices.iter().any(|v| !v.rhw.is_finite()) {
                return Err(Error::new(0, "设备插值需要有限的 RHW"));
            }
            let [uv_plane, uv_gradient] = if textured {
                affine_point_uv(
                    triangle,
                    sampling_filter(triangle.texture.as_ref().unwrap(), filter, presenting),
                )
            } else {
                [[0.; 4]; 2]
            };
            for (index, vertex) in triangle.vertices.iter().enumerate() {
                let w = if interpolate && vertex.rhw != 0. {
                    1. / vertex.rhw
                } else {
                    1.
                };
                let xy = [vertex.position[0], vertex.position[1]];
                let depth = if vertex.position[2].is_finite() {
                    vertex.position[2]
                } else {
                    0.
                };
                self.vertices.push(Vertex {
                    // D3D 的整数像素中心对应 Metal 的半整数中心。
                    position: [
                        ((xy[0] + 0.5) * 2. / size[0] as f32 - 1.) * w,
                        (1. - (xy[1] + 0.5) * 2. / size[1] as f32) * w,
                        // 齐次深度让设备裁剪生成的顶点保留正确的屏幕深度。
                        depth * w,
                        w,
                    ],
                    color: [
                        (vertex.color >> 16 & 255) as f32 / 255.,
                        (vertex.color >> 8 & 255) as f32 / 255.,
                        (vertex.color & 255) as f32 / 255.,
                        (vertex.color >> 24) as f32 / 255.,
                    ],
                    uv: triangle
                        .texture
                        .as_ref()
                        .filter(|_| textured)
                        .map_or([0.; 2], |t| t.uv[index]),
                    padding: [0.; 2],
                    uv_plane,
                    uv_gradient,
                });
            }
        }
        let bytes = std::mem::size_of_val(self.vertices.as_slice()) as u64;
        if bytes > 0 {
            if self
                .buffer
                .as_ref()
                .is_none_or(|buffer| buffer.length() < bytes)
            {
                self.buffer = Some(self.device.new_buffer(
                    bytes.next_power_of_two(),
                    MTLResourceOptions::StorageModeShared,
                ));
            }
            // Vertex 是无指针的 repr(C) 记录；wait 已排除上一帧的并发读取。
            unsafe {
                std::ptr::copy_nonoverlapping(
                    self.vertices.as_ptr().cast::<u8>(),
                    self.buffer.as_ref().unwrap().contents().cast(),
                    bytes as usize,
                );
            }
        }
        self.tiles.resize_with(canvas.tiles().len(), || None);
        for (index, source) in canvas.tiles().iter().enumerate() {
            let Some(source) = source else {
                self.tiles[index] = None;
                continue;
            };
            if source.size().contains(&0) {
                self.tiles[index] = None;
                continue;
            }
            validate_size(source.size())?;
            let version = canvas.tile_version(index);
            let slot = &mut self.tiles[index];
            if slot.as_ref().is_none_or(|tile| {
                tile.texture.width() != u64::from(source.size()[0])
                    || tile.texture.height() != u64::from(source.size()[1])
            }) {
                *slot = Some(Tile {
                    texture: sampled_texture(&self.device, source.size()),
                    version: None,
                    mips_ready: false,
                });
            }
            let tile = slot.as_mut().unwrap();
            if tile.version != version {
                tile.texture.replace_region(
                    region(source.size()),
                    0,
                    source.pixels().as_ptr().cast(),
                    source.stride() as u64,
                );
                tile.version = version;
                tile.mips_ready = false;
            }
        }
        let mut images = BTreeMap::new();
        for triangle in triangles {
            if triangle.is_culled() {
                continue;
            }
            let Some(FrameTexture {
                source: TextureSource::Image(source),
                ..
            }) = &triangle.texture
            else {
                continue;
            };
            if source.size().contains(&0) {
                continue;
            }
            let pointer = Arc::as_ptr(source) as usize;
            if images.contains_key(&pointer) {
                continue;
            }
            let image = if let Some(image) = self.images.remove(&pointer) {
                image
            } else {
                validate_size(source.size())?;
                let texture = sampled_texture(&self.device, source.size());
                texture.replace_region(
                    region(source.size()),
                    0,
                    source.pixels().as_ptr().cast(),
                    source.stride() as u64,
                );
                ImageTexture {
                    texture,
                    mips_ready: false,
                    _source: source.clone(),
                }
            };
            images.insert(pointer, image);
        }
        self.images = images;
        canvas.acknowledge_upload();
        Ok(())
    }

    fn prepare_mipmaps(&mut self, command: &CommandBufferRef, triangles: &[DrawCommand]) {
        let mut blit = None;
        for triangle in triangles.iter().filter(|triangle| !triangle.is_culled()) {
            let Some(source) = &triangle.texture else {
                continue;
            };
            if source.filter == Some(TextureFilter::Point) {
                continue;
            }
            let resource = match &source.source {
                TextureSource::Canvas(index) => self
                    .tiles
                    .get_mut(*index as usize)
                    .and_then(Option::as_mut)
                    .map(|tile| (&tile.texture, &mut tile.mips_ready)),
                TextureSource::Image(image) => self
                    .images
                    .get_mut(&(Arc::as_ptr(image) as usize))
                    .map(|image| (&image.texture, &mut image.mips_ready)),
            };
            if let Some((texture, ready)) = resource {
                if !*ready && texture.mipmap_level_count() > 1 {
                    blit.get_or_insert_with(|| command.new_blit_command_encoder())
                        .generate_mipmaps(texture);
                    *ready = true;
                }
            }
        }
        if let Some(blit) = blit {
            blit.end_encoding();
        }
    }

    fn encode(
        &self,
        command: &CommandBufferRef,
        target: &TextureRef,
        triangles: &[DrawCommand],
        canvas: &FrameCanvas<'_>,
        filter: TextureFilter,
        size: [u32; 2],
        presenting: bool,
    ) {
        let descriptor = RenderPassDescriptor::new();
        let color = descriptor.color_attachments().object_at(0).unwrap();
        color.set_texture(Some(target));
        color.set_load_action(MTLLoadAction::Clear);
        color.set_store_action(MTLStoreAction::Store);
        color.set_clear_color(MTLClearColor::new(0., 0., 0., 0.));
        let encoder = command.new_render_command_encoder(descriptor);
        let logical_per_pixel = [
            size[0] as f32 / target.width() as f32,
            size[1] as f32 / target.height() as f32,
        ];
        encoder.set_fragment_bytes(0, 8, logical_per_pixel.as_ptr().cast());
        encoder.set_render_pipeline_state(&self.pipelines[0]);
        let mut blend_mode = 0;
        let mut sampler_index = usize::MAX;
        encoder.set_cull_mode(MTLCullMode::None);
        encoder.set_vertex_buffer(0, self.buffer.as_deref(), 0);
        let bounds = Rect::from_xywh(0, 0, size[0] as i32, size[1] as i32);
        let scale_x = |x: i32| (x as u64 * target.width()).div_ceil(u64::from(size[0]));
        let scale_y = |y: i32| (y as u64 * target.height()).div_ceil(u64::from(size[1]));
        for (index, triangle) in triangles.iter().enumerate() {
            if triangle.is_culled() {
                continue;
            }
            let source = triangle
                .texture
                .as_ref()
                .and_then(|t| canvas.texture(&t.source));
            let Some(clip) = triangle.clip.unwrap_or(bounds).intersect(bounds) else {
                continue;
            };
            if triangle
                .vertices
                .iter()
                .any(|v| v.position[..2].iter().any(|v| !v.is_finite()))
                || source.is_some_and(|surface| surface.size().contains(&0))
                || source.is_some()
                    && triangle
                        .texture
                        .as_ref()
                        .is_some_and(|t| t.uv.iter().flatten().any(|v| !v.is_finite()))
            {
                continue;
            }
            let x = scale_x(clip.left);
            let y = scale_y(clip.top);
            let width = scale_x(clip.right) - x;
            let height = scale_y(clip.bottom) - y;
            if width == 0 || height == 0 {
                continue;
            }
            encoder.set_scissor_rect(MTLScissorRect {
                x,
                y,
                width,
                height,
            });
            let texture = triangle
                .texture
                .as_ref()
                .and_then(|t| match &t.source {
                    TextureSource::Canvas(tile) => self
                        .tiles
                        .get(*tile as usize)
                        .and_then(Option::as_ref)
                        .map(|tile| &*tile.texture),
                    TextureSource::Image(image) => self
                        .images
                        .get(&(Arc::as_ptr(image) as usize))
                        .map(|image| &*image.texture),
                })
                .unwrap_or(&self.white);
            let selected = if triangle.blend_mode <= 5 {
                triangle.blend_mode
            } else {
                0
            };
            if selected != blend_mode {
                encoder.set_render_pipeline_state(&self.pipelines[selected as usize]);
                blend_mode = selected;
            }
            let address = triangle
                .texture
                .as_ref()
                .map(|t| t.address)
                .unwrap_or_default();
            let selected_filter = triangle
                .texture
                .as_ref()
                .map_or(TextureFilter::Point, |source| {
                    sampling_filter(source, filter, presenting)
                });
            let address_index = usize::from(address[0] == TextureAddress::Wrap)
                | (usize::from(address[1] == TextureAddress::Wrap) << 1);
            let sampler = if presenting && selected_filter == TextureFilter::Linear {
                8 + address_index
            } else {
                (address_index << 1) | usize::from(selected_filter == TextureFilter::Linear)
            };
            if sampler != sampler_index {
                encoder.set_fragment_sampler_state(0, Some(&self.samplers[sampler]));
                sampler_index = sampler;
            }
            encoder.set_fragment_texture(0, Some(texture));
            encoder.draw_primitives(MTLPrimitiveType::Triangle, index as u64 * 3, 3);
        }
        encoder.end_encoding();
    }
}

impl GraphicsBackend for Renderer {
    fn render(
        &mut self,
        frame: &DrawList,
        canvas: &mut FrameCanvas<'_>,
        size: [u32; 2],
    ) -> Result<Surface> {
        ::metal::objc::rc::autoreleasepool(|| {
            self.render_offscreen(&frame.commands, canvas, size, frame.filter)
        })
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        let _ = self.wait();
    }
}

fn sampling_filter(
    source: &FrameTexture,
    filter: TextureFilter,
    presenting: bool,
) -> TextureFilter {
    // The presentation host chooses the default while offscreen draws keep the list filter.
    source.filter.unwrap_or(if presenting {
        TextureFilter::Linear
    } else {
        filter
    })
}

fn affine_point_uv(triangle: &DrawCommand, filter: TextureFilter) -> [[f32; 4]; 2] {
    let Some(texture) = &triangle.texture else {
        return [[0.; 4]; 2];
    };
    let rhw = triangle
        .vertices
        .map(|v| if v.rhw == 0. { 1. } else { v.rhw });
    if filter != TextureFilter::Point || rhw[0] <= 0. || rhw.iter().any(|&v| v != rhw[0]) {
        return [[0.; 4]; 2];
    }
    // 直接按像素中心求仿射 UV，避免设备重心插值把精确 texel 边界推向相邻像素。
    let p = triangle.vertices.map(|v| {
        [v.position[0], v.position[1]].map(|v| (f64::from(v) * 256. + 0.5).floor() / 256.)
    });
    let dx = [p[1][0] - p[0][0], p[2][0] - p[0][0]];
    let dy = [p[1][1] - p[0][1], p[2][1] - p[0][1]];
    let determinant = dx[0] * dy[1] - dx[1] * dy[0];
    if determinant == 0. || !determinant.is_finite() {
        return [[0.; 4]; 2];
    }
    let mut origin = [0., 0., 1., 0.];
    let mut gradient = [0.; 4];
    for axis in 0..2 {
        let base = f64::from(texture.uv[0][axis]);
        let delta = [
            f64::from(texture.uv[1][axis]) - base,
            f64::from(texture.uv[2][axis]) - base,
        ];
        let x = (delta[0] * dy[1] - delta[1] * dy[0]) / determinant;
        let y = (dx[0] * delta[1] - dx[1] * delta[0]) / determinant;
        origin[axis] = (base - x * p[0][0] - y * p[0][1]) as f32;
        gradient[axis] = x as f32;
        gradient[axis + 2] = y as f32;
    }
    if origin.iter().chain(&gradient).any(|v| !v.is_finite()) {
        return [[0.; 4]; 2];
    }
    [origin, gradient]
}

fn validate_size(size: [u32; 2]) -> Result<()> {
    if size.iter().any(|&axis| axis == 0 || axis > 16384) {
        return Err(Error::new(0, "Metal 目标尺寸超出范围"));
    }
    Ok(())
}

fn texture(device: &DeviceRef, size: [u32; 2], usage: MTLTextureUsage) -> Texture {
    make_texture(device, size, usage, 1)
}

fn sampled_texture(device: &DeviceRef, size: [u32; 2]) -> Texture {
    let levels = u64::from(size[0].max(size[1]).ilog2() + 1);
    make_texture(device, size, MTLTextureUsage::ShaderRead, levels)
}

fn make_texture(
    device: &DeviceRef,
    size: [u32; 2],
    usage: MTLTextureUsage,
    levels: u64,
) -> Texture {
    let descriptor = TextureDescriptor::new();
    descriptor.set_mipmap_level_count(levels);
    descriptor.set_texture_type(MTLTextureType::D2);
    descriptor.set_width(u64::from(size[0]));
    descriptor.set_height(u64::from(size[1]));
    descriptor.set_pixel_format(MTLPixelFormat::BGRA8Unorm);
    descriptor.set_storage_mode(if device.has_unified_memory() {
        MTLStorageMode::Shared
    } else {
        MTLStorageMode::Managed
    });
    descriptor.set_usage(usage);
    device.new_texture(&descriptor)
}

fn region(size: [u32; 2]) -> MTLRegion {
    MTLRegion {
        origin: MTLOrigin { x: 0, y: 0, z: 0 },
        size: MTLSize {
            width: u64::from(size[0]),
            height: u64::from(size[1]),
            depth: 1,
        },
    }
}

fn alpha_factor(factor: MTLBlendFactor) -> MTLBlendFactor {
    match factor {
        MTLBlendFactor::SourceColor => MTLBlendFactor::SourceAlpha,
        MTLBlendFactor::DestinationColor => MTLBlendFactor::DestinationAlpha,
        MTLBlendFactor::OneMinusDestinationColor => MTLBlendFactor::OneMinusDestinationAlpha,
        _ => factor,
    }
}
