use super::{
    CreateInfo, Failure, FfiResult, FrameTime,
    graphics::PRESENT,
    read_info,
    services::{Host, Resources},
    system::SystemHostCallbacks,
    view, window,
};
use katze_system2::{
    host::{
        audio::Mixer,
        font::Fonts,
        graphics::{Rect, Surface},
        input::DeviceBinding,
        media::DecodeMode,
        resources::ArchiveConfig,
        storage::{FolderPaths, ScriptSettings},
    },
    session::{FrameOutcome, FrameTime as GameTime, GameRuntime, GameSetup},
};

use std::sync::Arc;

pub(super) struct Create {
    detached_audio: bool,
    startup: Vec<u8>,
    entry: Vec<u8>,
    defaults: Vec<u8>,
    user: Vec<u8>,
    sound: Vec<u8>,
    sound_user: Vec<u8>,
    encoding: &'static encoding_rs::Encoding,
    fonts: Vec<Vec<u8>>,
    script_settings: Vec<u8>,
    folders: Option<FolderPaths>,
    export: Option<super::export::Services>,
}

impl Create {
    pub(super) unsafe fn copy(info: CreateInfo) -> FfiResult<Self> {
        if info.flags & !super::DETACHED_AUDIO != 0 {
            return Err(Failure::invalid("Unknown create flags"));
        }
        if info.entry.len == 0 || info.startup_xml.len == 0 {
            return Err(Failure::invalid("Entry name and startup XML are required"));
        }
        let encoding = if info.script_encoding.len == 0 {
            encoding_rs::SHIFT_JIS
        } else {
            let label = unsafe { view(info.script_encoding.data, info.script_encoding.len)? };
            encoding_rs::Encoding::for_label_no_replacement(label)
                .ok_or_else(|| Failure::invalid("Unknown script encoding"))?
        };
        let folders = if info.folders.is_null() {
            None
        } else {
            let input = unsafe { read_info(info.folders)? };
            if input.reserved != 0 {
                return Err(Failure::invalid("Folder paths reserved field must be zero"));
            }
            let copy =
                |value: super::Utf16| unsafe { view(value.data, value.len) }.map(<[_]>::to_vec);
            Some(FolderPaths {
                user_data: copy(input.user_data)?,
                common_data: copy(input.common_data)?,
                brand: copy(input.brand)?,
                title: copy(input.title)?,
                save: copy(input.save)?,
                imglib: copy(input.imglib)?,
            })
        };
        Ok(Self {
            detached_audio: info.flags & super::DETACHED_AUDIO != 0,
            startup: unsafe { info.startup_xml.copy()? },
            entry: unsafe { info.entry.copy()? },
            defaults: unsafe { info.game_defaults_xml.copy()? },
            user: unsafe { info.user_settings_xml.copy()? },
            sound: unsafe { info.sound_definition_xml.copy()? },
            sound_user: unsafe { info.sound_user_settings_xml.copy()? },
            encoding,
            fonts: unsafe { view(info.fonts, info.font_count)? }
                .iter()
                .map(|bytes| unsafe { bytes.copy() })
                .collect::<FfiResult<_>>()?,
            script_settings: unsafe { info.script_settings.copy()? },
            folders,
            export: (!info.export_host.is_null())
                .then(|| unsafe { super::export::Services::read(info.export_host) })
                .transpose()?,
        })
    }

    pub(super) fn start(
        self,
        host: Host,
        movie: Option<super::movie::Factory>,
        particle: Option<super::particle::Services>,
        model: Option<super::model::Services>,
        window: Option<window::Services>,
        system: Option<SystemHostCallbacks>,
    ) -> FfiResult<(Session, Option<Mixer>)> {
        let mut setup = GameSetup::standard().map_err(Failure::runtime)?;
        setup.set_media_decode_mode(DecodeMode::SessionBound);
        let optional = |bytes: &Vec<u8>| (!bytes.is_empty()).then_some(());
        let size = setup
            .configure_startup(
                &self.startup,
                optional(&self.defaults).map(|()| self.defaults.as_slice()),
                optional(&self.user).map(|()| self.user.as_slice()),
            )
            .map_err(Failure::runtime)?;
        let xml = std::str::from_utf8(&self.startup).map_err(Failure::runtime)?;
        let archive = ArchiveConfig::from_xml(xml).map_err(Failure::runtime)?;
        setup.set_archive_config(archive.clone());
        setup
            .set_game_resources(
                Resources {
                    host,
                    archive,
                    encoding: self.encoding,
                },
                &self.startup,
                optional(&self.sound).map(|()| self.sound.as_slice()),
                optional(&self.sound_user).map(|()| self.sound_user.as_slice()),
            )
            .map_err(Failure::runtime)?;
        setup.configure_canvas(size).map_err(Failure::runtime)?;
        if let Some(bindings) = setup.startup_input_bindings() {
            host.configure_input(bindings).map_err(Failure::runtime)?;
        }
        setup.set_input_device(host).map_err(Failure::runtime)?;
        setup.set_save_services(host);
        if let Some(export) = self.export {
            setup.set_export_services(export);
        }
        if let Some(folders) = self.folders {
            setup.set_folder_paths(folders);
        }
        if !self.script_settings.is_empty() {
            setup.set_script_settings(
                ScriptSettings::from_bytes(&self.script_settings).map_err(Failure::runtime)?,
            );
        }
        setup.set_file_services(host);
        setup.set_configuration_services(host);
        if host.0.render.is_some() {
            setup.set_readback_backend(host);
        }
        if let Some(movie) = movie {
            setup.set_movie_decoder_factory(movie);
        } else {
            #[cfg(feature = "builtin-mpeg")]
            setup.set_movie_decoder_factory(katze_system2::movie::MpegDecoderFactory);
        }
        if let Some(particle) = particle {
            setup.set_effect_services(particle);
        }
        if let Some(model) = model {
            setup.set_model_services(model);
        }
        let system = system.unwrap_or_default();
        system.install_native_trace(&mut setup);
        setup.set_system_services(system);
        let mut fonts = Fonts::new();
        fonts.set_resource_loader(move |name| host.open_font(name));
        for font in self.fonts {
            fonts.add_data(&font).map_err(Failure::runtime)?;
        }
        setup.set_fonts(fonts);
        setup
            .load_startup_language_tables()
            .map_err(Failure::runtime)?;
        let mut game = setup.start_game(&self.entry).map_err(Failure::runtime)?;
        let mixer = self
            .detached_audio
            .then(|| game.connect_audio_output())
            .transpose()
            .map_err(Failure::runtime)?;
        Ok((
            Session {
                game,
                host,
                window,
                system,
                window_closed: false,
                text_request: None,
                text_request_id: 0,
                size,
            },
            mixer,
        ))
    }
}

pub(super) struct Session {
    game: GameRuntime,
    host: Host,
    window: Option<window::Services>,
    system: SystemHostCallbacks,
    window_closed: bool,
    text_request: Option<Arc<str>>,
    text_request_id: u64,
    pub(super) size: [u32; 2],
}

impl Session {
    pub(super) fn uses_image_cursor(&self) -> bool {
        self.game.uses_image_cursor()
    }

    pub(super) fn set_input_bindings(&mut self, bindings: [DeviceBinding; 80]) {
        self.game.set_input_bindings(bindings);
    }

    pub(super) fn window_preferences(&self) -> FfiResult<window::Preferences> {
        self.game
            .window_preferences()
            .map(window::Preferences::from)
            .ok_or_else(Failure::internal)
    }

    pub(super) fn set_window_state(
        &mut self,
        content: Option<Rect>,
        mode: Option<u32>,
        fullscreen: Option<bool>,
    ) {
        self.game.set_window_content_rect(content);
        self.game.set_windowed_mode(mode);
        if let Some(fullscreen) = fullscreen {
            self.game.report_fullscreen(fullscreen);
        }
    }

    pub(super) fn step(&mut self, time: FrameTime) -> FfiResult<u32> {
        let result = self.advance(time);
        let messages = self.game.take_script_messages();
        self.system.dispatch_script_messages(messages);
        result
    }

    fn advance(&mut self, time: FrameTime) -> FfiResult<u32> {
        if self.window_closed {
            return Ok(1);
        }
        let outcome = self
            .game
            .advance(GameTime {
                tick: time.tick,
                increment: time.increment,
                system_time_ms: time.system_time_ms,
            })
            .map_err(Failure::runtime)?;
        let clipboard_requests = self.game.take_clipboard_requests();
        self.system.dispatch_clipboard(&clipboard_requests);
        match outcome {
            FrameOutcome::Running {
                interface_language_refreshed,
            } => {
                self.window_closed = match &mut self.window {
                    Some(window) => {
                        window.set_fullscreen(
                            self.game
                                .window_preferences()
                                .is_some_and(|prefs| prefs.fullscreen),
                        );
                        self.game.process_window_requests(window)
                    }
                    None => self.game.process_headless_window_requests(),
                }
                .map_err(Failure::runtime)?;
                let requests = self.game.take_window_requests();
                let menu_items = self.game.take_menu_item_requests();
                if let Some(window) = self.window.as_ref().filter(|_| !self.window_closed) {
                    window.dispatch_notifications(requests, menu_items, self.game.debug_mode());
                }
                Ok(u32::from(self.window_closed) | (u32::from(interface_language_refreshed) << 1))
            }
            FrameOutcome::Exited => Ok(1),
        }
    }

    pub(super) fn text_translation(&mut self) -> &mut katze_system2::message::TextTranslation {
        self.game.text_translation()
    }

    pub(super) fn text_entry(&mut self) -> FfiResult<(u64, Option<Arc<str>>)> {
        let Some(request) = self.game.text_entry_request() else {
            self.text_request = None;
            return Ok((0, None));
        };
        if !self
            .text_request
            .as_ref()
            .is_some_and(|previous| Arc::ptr_eq(previous, &request))
        {
            self.text_request_id = self
                .text_request_id
                .checked_add(1)
                .ok_or_else(Failure::internal)?;
            self.text_request = Some(request.clone());
        }
        Ok((self.text_request_id, Some(request)))
    }

    pub(super) fn complete_text_entry(&mut self, id: u64, text: Option<&str>) -> FfiResult<bool> {
        let Some(request) = &self.text_request else {
            return Ok(false);
        };
        if id != self.text_request_id {
            return Ok(false);
        }
        let accepted = self
            .game
            .complete_text_entry(request, text)
            .map_err(Failure::runtime)?;
        self.text_request = None;
        Ok(accepted)
    }

    pub(super) fn present_with(
        &mut self,
        render: impl FnOnce(
            &katze_system2::host::graphics::DrawList,
            &mut katze_system2::host::graphics::FrameCanvas<'_>,
            [u32; 2],
            Option<katze_system2::host::graphics::SequenceCapture<'_>>,
        ) -> katze_system2::Result<()>,
    ) -> FfiResult<()> {
        let size = self.size;
        self.game
            .present_frame(|list, canvas, capture| render(list, canvas, size, capture))
            .map_err(Failure::runtime)
    }

    pub(super) fn present(&mut self) -> FfiResult<()> {
        self.game
            .present_frame(|list, canvas, capture| {
                if let Some(capture) = capture {
                    let mut surface = Surface::new(self.size)?;
                    self.host.render_frame(
                        PRESENT,
                        list,
                        canvas,
                        self.size,
                        surface.pixels_mut(),
                    )?;
                    capture.write_bgra(self.size, surface.stride(), surface.pixels())?;
                } else {
                    self.host
                        .render_frame(PRESENT, list, canvas, self.size, &mut [])?;
                }
                Ok(())
            })
            .map_err(Failure::runtime)
    }

    pub(super) fn mix(&mut self, rate: u32, output: &mut [f32]) -> FfiResult<()> {
        self.game
            .mix_audio_stereo(rate, output)
            .map_err(Failure::runtime)
    }
}
