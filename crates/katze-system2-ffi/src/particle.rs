use super::{ABSENT, Bytes, Failure, FfiResult, OK, Status, graphics::Vertex, read_info};
use katze_system2::{
    Error, Result,
    host::{
        effect::{EffectServices, ParticleContext, ParticleFrame, ParticlePlayer, ParticleVertex},
        graphics::TextureAddress,
    },
    kcs::ScriptRandom,
};
use std::ffi::c_void;

impl From<ParticleVertex> for Vertex {
    fn from(vertex: ParticleVertex) -> Self {
        Self {
            position: vertex.position,
            reciprocal_w: vertex.rhw,
            argb: vertex.color,
            uv: vertex.uv,
        }
    }
}

impl From<Vertex> for ParticleVertex {
    fn from(vertex: Vertex) -> Self {
        Self {
            position: vertex.position,
            rhw: vertex.reciprocal_w,
            color: vertex.argb,
            uv: vertex.uv,
        }
    }
}

#[repr(C)]
pub struct Context {
    parameters: *const u32,
    surface_size: [u32; 2],
    texture_size: [f32; 2],
    depth_offset: f32,
    camera_depth: f32,
    has_source: u32,
    source_argb: u32,
    source_position_2d: [f32; 2],
    source_position_3d: [f32; 3],
    elapsed: u32,
    delta: u32,
    random: *mut c_void,
    next_integer: unsafe extern "C" fn(*mut c_void) -> u32,
    next_float: unsafe extern "C" fn(*mut c_void) -> f32,
}

#[repr(C)]
pub struct Frame {
    quads: *mut [Vertex; 4],
    offsets: *mut [f32; 4],
    flags: *mut u32,
    quad_count: usize,
    blend_mode: u32,
    texture_address: [u32; 2],
    active: u32,
}

pub type Open = unsafe extern "C" fn(u64, u32, Bytes, Bytes, *mut u64) -> Status;
pub type Update = unsafe extern "C" fn(u64, u64, u32, *const Context, *mut Frame) -> Status;
pub type End = unsafe extern "C" fn(u64, u64);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ParticleHostCallbacks {
    struct_size: u32,
    reserved: u32,
    context: u64,
    open: Option<Open>,
    update: Option<Update>,
    stop: Option<End>,
    close: Option<End>,
}

#[derive(Clone, Copy)]
pub(super) struct Services {
    context: u64,
    open: Open,
    update: Update,
    stop: End,
    close: End,
}

impl Services {
    pub(super) unsafe fn read(info: *const ParticleHostCallbacks) -> FfiResult<Self> {
        let info = unsafe { read_info(info)? };
        if info.reserved != 0 {
            return Err(Failure::invalid(
                "Particle host reserved field must be zero",
            ));
        }
        let (Some(open), Some(update), Some(stop), Some(close)) =
            (info.open, info.update, info.stop, info.close)
        else {
            return Err(Failure::invalid("Particle host callbacks are required"));
        };
        Ok(Self {
            context: info.context,
            open,
            update,
            stop,
            close,
        })
    }
}

impl EffectServices for Services {
    fn open_particle(
        &mut self,
        task_id: u32,
        name: &[u8],
        bytes: &[u8],
    ) -> Result<Option<Box<dyn ParticlePlayer>>> {
        let mut token = 0;
        let status = unsafe {
            (self.open)(
                self.context,
                task_id,
                Bytes::of(name),
                Bytes::of(bytes),
                &mut token,
            )
        };
        match status {
            OK => Ok(Some(Box::new(Player {
                services: *self,
                token,
            }))),
            ABSENT => Ok(None),
            status => Err(Error::new(
                0,
                format!("Host particle open returned {status}"),
            )),
        }
    }
}

unsafe extern "C" fn next_integer(random: *mut c_void) -> u32 {
    unsafe { &mut *random.cast::<ScriptRandom>() }.next_integer()
}

unsafe extern "C" fn next_float(random: *mut c_void) -> f32 {
    unsafe { &mut *random.cast::<ScriptRandom>() }.next_float()
}

struct Player {
    services: Services,
    token: u64,
}

impl Player {
    fn update(
        &mut self,
        operation: u32,
        context: ParticleContext<'_>,
        frame: ParticleFrame<'_>,
    ) -> Result<()> {
        let source = context.source.unwrap_or_default();
        let context = Context {
            parameters: context.parameters.as_ptr(),
            surface_size: context.surface_size,
            texture_size: context.texture_size,
            depth_offset: context.depth_offset,
            camera_depth: context.camera_depth,
            has_source: u32::from(context.source.is_some()),
            source_argb: source.color,
            source_position_2d: source.position_2d,
            source_position_3d: source.position_3d,
            elapsed: context.elapsed,
            delta: context.delta,
            random: std::ptr::from_mut(context.random).cast(),
            next_integer,
            next_float,
        };
        let mut quads: Vec<_> = frame
            .quads
            .iter()
            .map(|quad| quad.map(Vertex::from))
            .collect();
        let mut offsets = frame.offsets.to_vec();
        let mut flags = frame.flags.to_vec();
        let mut output = Frame {
            quads: quads.as_mut_ptr(),
            offsets: offsets.as_mut_ptr(),
            flags: flags.as_mut_ptr(),
            quad_count: quads.len(),
            blend_mode: *frame.blend_mode,
            texture_address: frame
                .texture_address
                .map(|value| u32::from(value == TextureAddress::Wrap)),
            active: u32::from(*frame.active),
        };
        let status = unsafe {
            (self.services.update)(
                self.services.context,
                self.token,
                operation,
                &context,
                &mut output,
            )
        };
        if status != OK {
            return Err(Error::new(
                0,
                format!("Host particle update returned {status}"),
            ));
        }
        if output.texture_address.iter().any(|&mode| mode > 1) {
            return Err(Error::new(
                0,
                "Invalid host particle texture addressing mode",
            ));
        }
        for (quad, update) in frame.quads.iter_mut().zip(quads) {
            *quad = update.map(ParticleVertex::from);
        }
        frame.offsets.copy_from_slice(&offsets);
        frame.flags.copy_from_slice(&flags);
        *frame.blend_mode = output.blend_mode;
        *frame.texture_address = output.texture_address.map(|value| {
            if value == 0 {
                TextureAddress::Mirror
            } else {
                TextureAddress::Wrap
            }
        });
        *frame.active = output.active != 0;
        Ok(())
    }
}

impl ParticlePlayer for Player {
    fn start(&mut self, context: ParticleContext<'_>, frame: ParticleFrame<'_>) -> Result<()> {
        self.update(1, context, frame)
    }

    fn advance(&mut self, context: ParticleContext<'_>, frame: ParticleFrame<'_>) -> Result<()> {
        self.update(2, context, frame)
    }

    fn stop(&mut self) {
        unsafe { (self.services.stop)(self.services.context, self.token) };
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        unsafe { (self.services.close)(self.services.context, self.token) };
    }
}
