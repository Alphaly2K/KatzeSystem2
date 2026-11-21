use super::{Bytes, OK, Status, services::Host};
use katze_system2::{
    Error, Result,
    host::graphics::{
        DrawList, FrameCanvas, GraphicsBackend, Surface, TextureAddress, TextureFilter,
    },
};
use std::collections::BTreeMap;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Vertex {
    pub(super) position: [f32; 3],
    pub(super) reciprocal_w: f32,
    pub(super) argb: u32,
    pub(super) uv: [f32; 2],
}

#[repr(C)]
struct Triangle {
    vertices: [Vertex; 3],
    texture_index: u32,
    filter: u32,
    address: [u32; 2],
    blend_mode: u32,
    clipped: u32,
    clip: [i32; 4],
}

#[repr(C)]
struct Texture {
    width: u32,
    height: u32,
    bgra: Bytes,
}

#[repr(C)]
pub struct Frame {
    width: u32,
    height: u32,
    triangles: *const Triangle,
    triangle_count: usize,
    textures: *const Texture,
    texture_count: usize,
}

pub type Render = unsafe extern "C" fn(u64, u32, *const Frame, *mut u8, usize) -> Status;

pub(super) const PRESENT: u32 = 1;
const READBACK: u32 = 2;

impl Host {
    pub(super) fn render_frame(
        self,
        purpose: u32,
        list: &DrawList,
        canvas: &FrameCanvas<'_>,
        [width, height]: [u32; 2],
        pixels: &mut [u8],
    ) -> Result<()> {
        let render = self
            .0
            .render
            .ok_or_else(|| Error::new(0, "Host render callback is not configured"))?;
        let mut indices = BTreeMap::new();
        let mut textures = Vec::new();
        let mut triangles = Vec::with_capacity(list.commands.len());
        for draw in &list.commands {
            if draw.is_culled() {
                continue;
            }
            let mut triangle = Triangle {
                vertices: draw.vertices.map(|vertex| Vertex {
                    position: vertex.position,
                    reciprocal_w: vertex.rhw,
                    argb: vertex.color,
                    uv: [0.; 2],
                }),
                texture_index: u32::MAX,
                filter: 0,
                address: [0; 2],
                blend_mode: draw.blend_mode,
                clipped: u32::from(draw.clip.is_some()),
                clip: draw.clip.map_or([0; 4], |clip| {
                    [clip.left, clip.top, clip.right, clip.bottom]
                }),
            };
            if let Some((texture, surface)) = draw.texture.as_ref().and_then(|texture| {
                canvas
                    .texture(&texture.source)
                    .map(|surface| (texture, surface))
            }) {
                triangle.texture_index =
                    *indices.entry(surface as *const Surface).or_insert_with(|| {
                        let index = textures.len() as u32;
                        let [width, height] = surface.size();
                        textures.push(Texture {
                            width,
                            height,
                            bgra: Bytes::of(surface.pixels()),
                        });
                        index
                    });
                for (vertex, uv) in triangle.vertices.iter_mut().zip(texture.uv) {
                    vertex.uv = uv;
                }
                triangle.filter = match texture.filter.unwrap_or(list.filter) {
                    TextureFilter::Point => 0,
                    TextureFilter::Linear => 1,
                };
                triangle.address = texture.address.map(|mode| match mode {
                    TextureAddress::Mirror => 0,
                    TextureAddress::Wrap => 1,
                });
            }
            triangles.push(triangle);
        }
        let frame = Frame {
            width,
            height,
            triangles: triangles.as_ptr(),
            triangle_count: triangles.len(),
            textures: textures.as_ptr(),
            texture_count: textures.len(),
        };
        let output = if pixels.is_empty() {
            std::ptr::null_mut()
        } else {
            pixels.as_mut_ptr()
        };
        let status = unsafe { render(self.0.context, purpose, &frame, output, pixels.len()) };
        if status != OK {
            return Err(Error::new(0, format!("Host render returned {status}")));
        }
        Ok(())
    }
}

impl GraphicsBackend for Host {
    fn render(
        &mut self,
        list: &DrawList,
        canvas: &mut FrameCanvas<'_>,
        size: [u32; 2],
    ) -> Result<Surface> {
        let mut surface = Surface::new(size)?;
        self.render_frame(READBACK, list, canvas, size, surface.pixels_mut())?;
        Ok(surface)
    }
}
