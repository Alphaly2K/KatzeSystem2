#[allow(dead_code, unused_imports)]
#[path = "../../../examples/support/mod.rs"]
mod support;

#[cfg(feature = "device-audio")]
mod audio;
mod api;
mod cover;
mod frames;
mod input;
#[cfg(target_os = "macos")]
mod metal;
mod movie;
mod script_log;
mod storage;
mod window;
use input::Device;
use storage::Storage;

use katze_system2::{
    graphics::RenderTarget,
    host::{
        graphics::{self, GraphicsBackend, software::SoftwareBackend},
        resources::{ResourceMode, ResourceServices},
        storage::SharedSource,
    },
};
use std::{
    collections::VecDeque,
    ffi::{CStr, c_char, c_void},
    ptr, slice,
    sync::Arc,
};

const OK: i32 = 0;
const ABSENT: i32 = 1;
const INVALID: i32 = -1;
const ERROR: i32 = -5;

use katze_system2_ffi::host_types::{
    Bytes, CreateInfo, DateTime, FolderPathsInput, Frame, HostCallbacks, ModelHostCallbacks,
    MovieHostCallbacks, OpenRequest, OpenedSource, SystemHostCallbacks, Utf16,
};

#[repr(C)]
struct Host {
    create: CreateInfo,
    callbacks: HostCallbacks,
    game: support::Game,
    defaults: Vec<u8>,
    sound: Vec<u8>,
    _fonts: Vec<Vec<u8>>,
    storage: Option<Storage>,
    directory: Vec<u16>,
    folder_paths: FolderPathsInput,
    user_settings: Vec<u8>,
    sound_settings: Vec<u8>,
    script_settings: Vec<u8>,
    font_views: Vec<Bytes>,
    picture: Option<graphics::Surface>,
    #[cfg(target_os = "macos")]
    shared_texture: metal::SharedTexture,
    open_sources: usize,
    window_callbacks: katze_system2_ffi::host_types::WindowHostCallbacks,
    window_actions: VecDeque<u32>,
    system_callbacks: SystemHostCallbacks,
    script_messages: Vec<String>,
    input: Device,
}

unsafe fn bytes<'a>(input: Bytes) -> &'a [u8] {
    if input.len == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(input.data, input.len) }
    }
}

unsafe extern "C" fn open(
    context: u64,
    request: *const OpenRequest,
    out: *mut OpenedSource,
) -> i32 {
    let (host, request) = unsafe { (&mut *(context as *mut Host), &*request) };
    let name = unsafe { bytes(request.name.bytes) };
    if request.kind == 2 && request.name.encoding == 1 {
        let source = host.storage.as_ref().and_then(|storage| storage.open(name));
        return publish_source(host, out, source);
    }
    if request.kind == 3 && request.name.encoding == 1 {
        let source = encoding_rs::SHIFT_JIS
            .decode_without_bom_handling_and_without_replacement(name)
            .and_then(|name| support::game_path(&host.game.router.root, &name))
            .and_then(support::open_file);
        return publish_source(host, out, source);
    }
    if request.kind != 1 {
        return ABSENT;
    }
    let mode = match request.mode {
        1 => ResourceMode::File,
        2 => ResourceMode::Archive,
        3 => ResourceMode::LooseFirst,
        4 => ResourceMode::ArchiveFirst,
        _ => return INVALID,
    };
    if mode == ResourceMode::File {
        if let Some(source) = host
            .storage
            .as_ref()
            .and_then(|storage| storage.open_script_file(request.name.encoding, name))
        {
            return publish_source(host, out, Some(source));
        }
    }
    let source = match request.name.encoding {
        1 => host.game.router.open(name, mode),
        2 if name.len() % 2 == 0 => {
            let name: Vec<_> = name
                .chunks_exact(2)
                .map(|b| u16::from_ne_bytes([b[0], b[1]]))
                .collect();
            host.game.router.open_utf16(&name, mode)
        }
        _ => return INVALID,
    };
    match source {
        Ok(source) => publish_source(host, out, source),
        Err(_) => ERROR,
    }
}

fn publish_source(host: &mut Host, out: *mut OpenedSource, source: Option<SharedSource>) -> i32 {
    let Some(source) = source else {
        return ABSENT;
    };
    let Ok(len) = source.len() else {
        return ERROR;
    };
    host.open_sources += 1;
    let token = Box::into_raw(Box::new(source)) as u64;
    unsafe {
        *out = OpenedSource { token, len };
    }
    OK
}

unsafe extern "C" fn read_at(
    _: u64,
    token: u64,
    offset: u64,
    buffer: *mut u8,
    capacity: usize,
    count: *mut usize,
) -> i32 {
    let source = unsafe { &*(token as *const SharedSource) };
    let buffer = if capacity == 0 {
        &mut []
    } else {
        unsafe { slice::from_raw_parts_mut(buffer, capacity) }
    };
    match source.read_at(offset, buffer) {
        Ok(written) => {
            unsafe {
                *count = written;
            }
            OK
        }
        Err(_) => ERROR,
    }
}

unsafe extern "C" fn close(context: u64, token: u64) {
    unsafe {
        drop(Box::from_raw(token as *mut SharedSource));
        (*(context as *mut Host)).open_sources -= 1;
    }
}

fn render_frame(
    frame: &Frame,
    backend: &mut dyn GraphicsBackend,
) -> katze_system2::Result<graphics::Surface> {
    let textures = if frame.texture_count == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(frame.textures, frame.texture_count) }
    };
    let textures: Vec<_> = textures
        .iter()
        .map(|image| {
            let pixels = unsafe { bytes(image.bgra) };
            graphics::Surface::from_bgra([image.width, image.height], pixels.into()).map(Arc::new)
        })
        .collect::<katze_system2::Result<_>>()?;
    let triangles = if frame.triangle_count == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(frame.triangles, frame.triangle_count) }
    };
    let mut draw = graphics::DrawList {
        commands: Vec::with_capacity(triangles.len()),
        filter: graphics::TextureFilter::Point,
    };
    for triangle in triangles {
        let texture =
            textures
                .get(triangle.texture_index as usize)
                .map(|image| graphics::FrameTexture {
                    source: graphics::TextureSource::Image(Arc::clone(image)),
                    uv: triangle.vertices.map(|v| v.uv),
                    address: triangle.address.map(|value| {
                        if value == 1 {
                            graphics::TextureAddress::Wrap
                        } else {
                            graphics::TextureAddress::Mirror
                        }
                    }),
                    filter: Some(if triangle.filter == 1 {
                        graphics::TextureFilter::Linear
                    } else {
                        graphics::TextureFilter::Point
                    }),
                });
        draw.commands.push(graphics::DrawCommand {
            vertices: triangle.vertices.map(|v| graphics::ProjectedVertex {
                position: v.position,
                rhw: v.reciprocal_w,
                color: v.argb,
            }),
            texture,
            blend_mode: triangle.blend_mode,
            clip: (triangle.clipped != 0).then_some(graphics::Rect {
                left: triangle.clip[0],
                top: triangle.clip[1],
                right: triangle.clip[2],
                bottom: triangle.clip[3],
            }),
        });
    }
    let mut canvas = RenderTarget::new([1, 1])?;
    backend.render(
        &draw,
        &mut canvas.frame_canvas(),
        [frame.width, frame.height],
    )
}

unsafe extern "C" fn render(
    context: u64,
    purpose: u32,
    frame: *const Frame,
    out: *mut u8,
    capacity: usize,
) -> i32 {
    let (host, frame) = unsafe { (&mut *(context as *mut Host), &*frame) };
    #[cfg(target_os = "macos")]
    if purpose == 2 && !out.is_null() {
        let mut surface = host
            .shared_texture
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(output) = surface.as_mut() {
            match render_frame(frame, &mut output.renderer) {
                Ok(picture) if picture.pixels().len() == capacity => {
                    unsafe { ptr::copy_nonoverlapping(picture.pixels().as_ptr(), out, capacity) };
                    return OK;
                }
                Ok(_) => return INVALID,
                Err(error) => eprintln!("Metal readback: {error}"),
            }
        }
    }
    let picture = match render_frame(frame, &mut SoftwareBackend) {
        Ok(picture) => picture,
        Err(error) => {
            eprintln!("render: {error}");
            return ERROR;
        }
    };
    if !out.is_null() {
        if picture.pixels().len() != capacity {
            return INVALID;
        }
        unsafe {
            ptr::copy_nonoverlapping(picture.pixels().as_ptr(), out, capacity);
        }
    }
    if purpose == 1 {
        host.picture = Some(picture);
    }
    OK
}

unsafe extern "C" fn local_time(_: u64, out: *mut DateTime) -> u32 {
    let time = support::local_date_time();
    unsafe {
        *out = DateTime {
            year: time.year,
            month: time.month,
            weekday: time.weekday,
            day: time.day,
            hour: time.hour,
            minute: time.minute,
            second: time.second,
        };
    }
    1
}

fn fallback_fonts() -> Vec<Vec<u8>> {
    use fontdb::{Database, Family, Query, Source};
    let mut database = Database::new();
    database.load_system_fonts();
    let groups: &[&[Family<'_>]] = &[
        &[
            Family::Name("Noto Sans CJK SC"),
            Family::Name("PingFang SC"),
            Family::Name("Microsoft YaHei"),
            Family::Name("Arial Unicode MS"),
        ],
        &[
            Family::Name("Noto Sans CJK JP"),
            Family::Name("Hiragino Sans"),
            Family::Name("Yu Gothic"),
        ],
        &[Family::Name("Arial"), Family::SansSerif],
    ];
    let mut paths = std::collections::BTreeSet::new();
    groups
        .iter()
        .filter_map(|families| {
            families.iter().find_map(|family| {
                let id = database.query(&Query {
                    families: std::slice::from_ref(family),
                    ..Query::default()
                })?;
                let face = database.face(id)?;
                let Source::File(path) = &face.source else {
                    return None;
                };
                if std::fs::metadata(path).ok()?.len() > 64 * 1024 * 1024 || !paths.insert(path) {
                    return None;
                }
                std::fs::read(path).ok()
            })
        })
        .collect()
}

fn mount(
    root: &str,
    encoding: &str,
    save_directory: &str,
) -> Result<*const c_void, Box<dyn std::error::Error>> {
    let mut game = support::load_game_with_encoding(root, encoding)?;
    let defaults = game.router.resolve(b"config", b"gamedef")?;
    let defaults = game
        .router
        .read(&defaults, ResourceMode::ArchiveFirst)?
        .unwrap_or_default();
    let doc = katze_system2::resource::XmlDocument::parse(game.startup.as_bytes())?;
    let sound_name = doc.wide_text(b"SOUNDCONFIG")?.unwrap_or_default();
    let sound = if sound_name.is_empty() {
        Vec::new()
    } else {
        let name = game.router.resolve_utf16(b"config", &sound_name)?;
        game.router
            .read_utf16(&name, ResourceMode::LooseFirst)?
            .unwrap_or_default()
    };
    let storage = (!save_directory.is_empty())
        .then(|| Storage::new(save_directory, &sound_name, game.router.script_encoding))
        .transpose()?;
    let directory = storage.as_ref().map_or_else(Vec::new, |storage| {
        storage
            .directory()
            .to_string_lossy()
            .encode_utf16()
            .collect()
    });
    let read_config = |name| {
        storage
            .as_ref()
            .map_or_else(Vec::new, |storage| storage.read_config(name))
    };
    let user_settings = read_config("setup.xml");
    let sound_settings = if sound.is_empty() {
        Vec::new()
    } else {
        storage
            .as_ref()
            .and_then(Storage::sound_name)
            .map_or_else(Vec::new, read_config)
    };
    let script_settings = read_config("script-settings.dat");
    let fonts = fallback_fonts();
    let font_views = fonts.iter().map(|bytes| Bytes::of(bytes)).collect();
    let mut host = Box::new(Host {
        // The layout is plain C data. Fill the pointers once their owners are boxed.
        create: unsafe { std::mem::zeroed() },
        callbacks: HostCallbacks {
            struct_size: size_of::<HostCallbacks>() as u32,
            reserved: 0,
            context: 0,
            open: Some(open),
            read_at: Some(read_at),
            close: Some(close),
            store: Some(storage::store),
            input: Some(input::sample),
            render: Some(render),
            configure_input: Some(input::configure),
        },
        game,
        defaults,
        sound,
        _fonts: fonts,
        storage,
        directory,
        folder_paths: unsafe { std::mem::zeroed() },
        user_settings,
        sound_settings,
        script_settings,
        font_views,
        picture: None,
        #[cfg(target_os = "macos")]
        shared_texture: Default::default(),
        open_sources: 0,
        window_callbacks: window::callbacks(),
        window_actions: VecDeque::new(),
        system_callbacks: SystemHostCallbacks::with_local_time(local_time),
        script_messages: Vec::new(),
        input: Device::default(),
    });
    host.callbacks.context = (&mut *host as *mut Host) as u64;
    host.window_callbacks.context = host.callbacks.context;
    host.folder_paths.struct_size = size_of::<FolderPathsInput>() as u32;
    host.folder_paths.save = Utf16 {
        data: host.directory.as_ptr(),
        len: host.directory.len(),
    };
    host.create = CreateInfo {
        struct_size: size_of::<CreateInfo>() as u32,
        flags: 1,
        host: &host.callbacks,
        window: &host.window_callbacks,
        system: &host.system_callbacks,
        movie: movie::callbacks(),
        startup_xml: Bytes::of(host.game.startup.as_bytes()),
        entry: Bytes::of(host.game.start.as_bytes()),
        game_defaults_xml: Bytes::of(&host.defaults),
        user_settings_xml: Bytes::of(&host.user_settings),
        sound_user_settings_xml: Bytes::of(&host.sound_settings),
        script_settings: Bytes::of(&host.script_settings),
        folders: if host.storage.is_some() {
            &host.folder_paths
        } else {
            ptr::null()
        },
        sound_definition_xml: Bytes::of(&host.sound),
        script_encoding: Bytes::of(host.game.router.script_encoding.name().as_bytes()),
        fonts: host.font_views.as_ptr(),
        font_count: host.font_views.len(),
        ..host.create
    };
    Ok(Box::into_raw(host).cast())
}

/// # Safety
/// Non-null arguments must point to NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_mount(
    root: *const c_char,
    encoding: *const c_char,
    save_directory: *const c_char,
) -> *const c_void {
    if root.is_null() || encoding.is_null() || save_directory.is_null() {
        return ptr::null();
    }
    let texts = unsafe {
        (
            CStr::from_ptr(root).to_str(),
            CStr::from_ptr(encoding).to_str(),
            CStr::from_ptr(save_directory).to_str(),
        )
    };
    let (Ok(root), Ok(encoding), Ok(save_directory)) = texts else {
        return ptr::null();
    };
    match mount(root, encoding, save_directory) {
        Ok(host) => host,
        Err(error) => {
            eprintln!("Cannot mount game: {error}");
            ptr::null()
        }
    }
}

/// # Safety
/// Call once on a live mount before creating its session. The table is borrowed
/// until create returns. Its callbacks and context must outlive the session.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_set_movie_host(
    info: *const c_void,
    movie: *const MovieHostCallbacks,
) -> i32 {
    if info.is_null() || movie.is_null() {
        return INVALID;
    }
    let info = info.cast::<CreateInfo>().cast_mut();
    unsafe { ptr::addr_of_mut!((*info).movie).write(movie) };
    OK
}

/// # Safety
/// Call once on a live mount before creating its session. The table is borrowed
/// until create returns. Its callbacks and context must outlive the session.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_set_model_host(
    info: *const c_void,
    model: *const ModelHostCallbacks,
) -> i32 {
    if info.is_null() || model.is_null() {
        return INVALID;
    }
    let info = info.cast::<CreateInfo>().cast_mut();
    unsafe { ptr::addr_of_mut!((*info).model).write(model) };
    OK
}

/// # Safety
/// `info` is a live mount. `output` must be writable for `capacity` bytes.
/// Call after the session returns from presentation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_pixels(
    info: *const c_void,
    output: *mut u8,
    capacity: usize,
) -> usize {
    if info.is_null() || output.is_null() {
        return 0;
    }
    let host = unsafe { &*info.cast::<Host>() };
    let Some(picture) = &host.picture else {
        return 0;
    };
    let pixels = picture.pixels();
    if capacity < pixels.len() {
        return 0;
    }
    unsafe {
        ptr::copy_nonoverlapping(pixels.as_ptr(), output, pixels.len());
    }
    pixels.len()
}

/// # Safety
/// Pass the mount once after all calls on its session have finished and the
/// session has been destroyed. A failed create does not own the mount.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_unmount(info: *const c_void) -> usize {
    if info.is_null() {
        return 0;
    }
    let host = unsafe { Box::from_raw(info.cast_mut().cast::<Host>()) };
    host.open_sources
}
