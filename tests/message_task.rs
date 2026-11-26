use katze_system2::{
    Error, Result,
    expression::State,
    graphics::{Drawables, GraphicsFactory, Projection, RenderTarget, Transform},
    host::{
        font::{FontRequest, FontServices, GlyphMask, TextEncoding},
        graphics::{Rect, Surface, TextureFilter},
    },
    kcs::{Host, Interpreter, NativeReturn, Program},
    message::{MessageDefaults, MessageFactory, MessageObject},
    runtime::{BaseObject, KcsFactory, ObjectFactory, ProgramLoader, Runtime, TaskObject, kind},
    task::{Command, CommandBuffers},
};

struct Fonts;
impl FontServices for Fonts {
    fn validate(&mut self, request: &FontRequest) -> Result<()> {
        if request.name != [b'T' as u16]
            || request.backend != 0
            || request.glyph_parameter != 0
            || request.measure_parameter != 0
        {
            return Err(Error::new(0, "合成字体不支持此请求"));
        }
        Ok(())
    }
    fn measure(&mut self, request: &FontRequest, _: char, _: u32) -> Result<i32> {
        self.validate(request)?;
        Ok(4)
    }
    fn rasterize(&mut self, request: &FontRequest, _: char, _: u32) -> Result<GlyphMask> {
        self.validate(request)?;
        GlyphMask::new([2; 2], [1; 2], 4, vec![64; 4])
    }
}

fn set(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
fn configuration(encoding: TextEncoding, submit: bool) -> Vec<u8> {
    let unicode = encoding == TextEncoding::Unicode;
    let mut bytes = vec![0; if unicode { 0x12c } else { 0xe8 }];
    let length = bytes.len() as u32;
    set(&mut bytes, 0, length);
    for (at, value) in [
        (8, 24),
        (12, 12),
        (16, 0x0033_2211),
        (0x64, 1),
        (0x74, 10),
        (0x84, b'T' as u32),
    ] {
        set(&mut bytes, at, value);
    }
    for i in 0..5 {
        set(&mut bytes, 0x1c + i * 4, 4);
        set(&mut bytes, 0x30 + i * 4, 2);
    }
    let end = if unicode { 0x120 } else { 0xdc };
    for (at, value) in [(end, 2), (end + 4, 3), (end + 8, u32::from(submit))] {
        set(&mut bytes, at, value);
    }
    bytes
}
fn command(id: u32, code: u32, b: u32) -> Command {
    Command {
        target: id,
        sender: 0,
        code,
        data: [0, b, 0],
    }
}

struct Reject;
impl ObjectFactory for Reject {
    fn create(&mut self, _: u32, _: u32, _: &[u8]) -> Result<Box<dyn TaskObject>> {
        Err(Error::new(0, "合成工厂无此类型"))
    }
}

#[test]
fn defaults_write_only_tagged_configuration_and_require_explicit_global_settings() {
    let mut rt = Runtime::new(
        0,
        kind::ROOT,
        Box::new(BaseObject::new()),
        State::new(0),
        MessageFactory { fallback: Reject },
    );
    for (encoding, kind, code, length, capacity) in [
        (TextEncoding::Cp932, kind::STRING_PLANE, 455, 0xe8, 32),
        (
            TextEncoding::Unicode,
            kind::STRING_PLANE_UTF8,
            476,
            0x12c,
            64,
        ),
    ] {
        let id = rt.create(0, kind, b"defaults", b"").unwrap();
        rt.host_mut().message_defaults = None;
        rt.dispatch_command(0, command(id, code, 0)).unwrap();
        let mut config = vec![0xa5; length + 7];
        let original = config.clone();
        let query = |rt: &mut Runtime<_>, config: &mut [u8]| {
            rt.dispatch_command_with_buffers(
                0,
                command(id, code, 0),
                &mut CommandBuffers {
                    data1: Some(config),
                    ..Default::default()
                },
            )
        };
        query(&mut rt, &mut config).unwrap();
        assert_eq!(config, original);
        set(&mut config, 0, length as u32);
        let tagged = config.clone();
        assert!(
            query(&mut rt, &mut config)
                .unwrap_err()
                .message
                .contains("消息默认设置")
        );
        assert_eq!(config, tagged);
        let mut name = vec![b'T' as u16; capacity - 1];
        name.extend([0, b'X' as u16]);
        rt.host_mut().message_defaults = Some(MessageDefaults {
            font_name: name,
            bold: true,
            reveal: true,
            shadow: u32::MAX,
            outline: 0x12345678,
            glyph_parameter: Some(0),
            ..Default::default()
        });
        assert!(query(&mut rt, &mut config[..4]).is_err());
        assert_eq!(config, tagged);
        query(&mut rt, &mut config).unwrap();
        let words = |offset: usize, count: usize| {
            config[offset..offset + count * 4]
                .chunks_exact(4)
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
                .collect::<Vec<_>>()
        };
        assert_eq!(words(0, 4), [length as u32, 1, 800, 600]);
        assert_eq!(words(0x1c, 5), [24; 5]);
        assert_eq!(words(0x30, 5), [10; 5]);
        assert_eq!(
            words(0x84 + capacity * 2, 5),
            [700, u32::MAX, 0x12345678, 0, 60]
        );
        let expected = rt
            .host()
            .message_defaults
            .as_ref()
            .unwrap()
            .configuration(encoding)
            .unwrap();
        assert_eq!(&config[..length], expected);
        assert_eq!(&config[length..], &[0xa5; 7]);
        assert!(rt.drawables().get(id).is_none());
        rt.host_mut().message_defaults.as_mut().unwrap().font_name = vec![b'T' as u16; capacity];
        let original = config.clone();
        assert!(
            query(&mut rt, &mut config)
                .unwrap_err()
                .message
                .contains("容量")
        );
        assert_eq!(config, original);
    }
}

#[test]
fn ordinary_text_queries_reject_missing_deleted_and_unconfigured_targets() {
    struct Query {
        native: u32,
        target: u32,
        extra: bool,
    }
    impl ProgramLoader for Query {
        fn load(&mut self, _: &[u8]) -> Result<Option<Program>> {
            let mut code = vec![];
            for value in std::iter::once(self.target).chain(self.extra.then_some(0)) {
                code.extend([0x25, 3]);
                code.extend(value.to_le_bytes());
            }
            code.extend([0x2b, 3]);
            code.extend(self.native.to_le_bytes());
            code.push(3);
            code.extend((if self.extra { 8u32 } else { 4 }).to_le_bytes());
            code.push(0x3b);
            Ok(Some(Program::from_code(&code, vec![], 64)?))
        }
    }
    for native in [129, 616, 884] {
        let cases = if native == 129 {
            vec![
                (0, kind::TEXT_WINDOW, false, false, "目标"),
                (99, kind::TEXT_WINDOW, false, false, "目标"),
                (1, kind::STRING_PLANE, false, false, "目标"),
                (1, kind::TEXT_WINDOW, true, false, "目标"),
                (1, kind::TEXT_WINDOW, false, true, "参数字节数"),
            ]
        } else {
            vec![
                (0, kind::STRING_PLANE, false, false, "目标"),
                (99, kind::STRING_PLANE, false, false, "目标"),
                (1, kind::STRING_PLANE_UTF8, false, false, "目标"),
                (1, kind::STRING_PLANE, true, false, "目标"),
                (1, kind::STRING_PLANE, false, false, "显示对象"),
                (1, kind::STRING_PLANE, false, true, "参数字节数"),
            ]
        };
        for (target, object_kind, delete, extra, diagnostic) in cases {
            let mut rt = Runtime::new(
                0,
                kind::ROOT,
                Box::new(BaseObject::new()),
                State::new(0),
                MessageFactory {
                    fallback: KcsFactory::new(Query {
                        native,
                        target,
                        extra,
                    }),
                },
            );
            let text = rt.create(0, object_kind, b"text", b"").unwrap();
            if delete {
                rt.dispatch_command(0, command(text, 3, 0)).unwrap();
            }
            let caller = rt.create(0, kind::ORDINARY, b"query", b"").unwrap();
            let error = rt.update(0, 0).unwrap_err();
            assert!(error.message.contains(diagnostic), "{}", error.message);
            assert!(
                rt.object(caller)
                    .unwrap()
                    .interpreter()
                    .unwrap()
                    .stack_bytes()
                    .is_empty()
            );
        }
    }
}

struct MessageProgram {
    address: u32,
}
impl ProgramLoader for MessageProgram {
    fn load(&mut self, _: &[u8]) -> Result<Option<Program>> {
        fn ins(code: &mut Vec<u8>, opcode: u8, words: &[u32]) {
            code.push(opcode);
            for word in words {
                code.push(3);
                code.extend(word.to_le_bytes());
            }
        }
        fn call(code: &mut Vec<u8>, native: u32, words: &[u32]) {
            for word in words {
                ins(code, 0x25, &[*word]);
            }
            ins(code, 0x2b, &[native, words.len() as u32 * 4]);
        }
        fn wait(code: &mut Vec<u8>) {
            call(code, 71, &[48]);
            ins(code, 0x26, &[8]);
        }
        let mut code = vec![];
        ins(&mut code, 0x25, &[0xdeadbeef]);
        call(&mut code, 611, &[1, self.address]);
        wait(&mut code);
        call(&mut code, 612, &[1, self.address]);
        call(&mut code, 620, &[u32::MAX, 0]);
        call(&mut code, 621, &[1, 0x10041, u32::MAX]);
        wait(&mut code);
        call(&mut code, 613, &[1, self.address]);
        call(&mut code, 614, &[1, 320]);
        call(&mut code, 616, &[1]);
        ins(&mut code, 0x26, &[0]);
        call(&mut code, 619, &[1, 0]);
        call(&mut code, 884, &[1]);
        ins(&mut code, 0x26, &[4]);
        call(&mut code, 616, &[1]);
        ins(&mut code, 0x26, &[12]);
        wait(&mut code);
        call(&mut code, 618, &[1]);
        call(&mut code, 614, &[1, 336]);
        call(&mut code, 884, &[1]);
        ins(&mut code, 0x26, &[20]);
        call(&mut code, 616, &[1]);
        ins(&mut code, 0x26, &[24]);
        call(&mut code, 695, &[1, 0]);
        call(&mut code, 619, &[1, 1]);
        call(&mut code, 617, &[1]);
        call(&mut code, 884, &[1]);
        ins(&mut code, 0x26, &[28]);
        wait(&mut code);
        call(&mut code, 615, &[1]);
        call(&mut code, 616, &[1]);
        ins(&mut code, 0x26, &[36]);
        ins(&mut code, 0x26, &[40]);
        ins(&mut code, 0x3b, &[]);
        let mut data = vec![0xa5; 384];
        set(&mut data, 16, b'B' as u32);
        data[320..331].copy_from_slice(b"A%c[G16]\0\0\0");
        data[336..338].copy_from_slice(b"C\0");
        if self.address & 0x80000000 == 0 {
            set(&mut data, self.address as usize, 0xe8);
        }
        Ok(Some(Program::from_code(&code, data, 256)?))
    }
}

#[test]
fn ordinary_text_calls_write_vm_configuration_and_render_segmented_messages() {
    for budget in [1, 4096] {
        for address in [64, 0x80000040] {
            let mut factory = KcsFactory::new(MessageProgram { address });
            factory.external = katze_system2::memory::SharedMemory::new(vec![0; 384]).unwrap();
            let mut rt = Runtime::new(
                0,
                kind::ROOT,
                Box::new(BaseObject::new()),
                State::new(0),
                MessageFactory {
                    fallback: GraphicsFactory { fallback: factory },
                },
            );
            rt.set_budget(budget, 1 << 20);
            rt.set_fonts(Fonts);
            rt.host_mut().message_time_scale = Some(10);
            rt.host_mut().message_defaults = Some(MessageDefaults {
                font_name: vec![b'T' as u16],
                glyph_parameter: Some(0),
                ..Default::default()
            });
            rt.drawing_mut().enabled = true;
            rt.drawing_mut().active = true;
            rt.drawing_mut().target = Some(RenderTarget::new([32, 24]).unwrap());
            let text = rt.create(0, kind::STRING_PLANE, b"text", b"").unwrap();
            assert_eq!(text, 1);
            let caller = rt.create(0, kind::ORDINARY, b"caller", b"").unwrap();
            if address & 0x80000000 != 0 {
                rt.object_mut(caller)
                    .unwrap()
                    .interpreter_mut()
                    .unwrap()
                    .write(address - 4, &[0xa5; 240])
                    .unwrap();
                rt.object_mut(caller)
                    .unwrap()
                    .interpreter_mut()
                    .unwrap()
                    .write(address, &0xe8u32.to_le_bytes())
                    .unwrap();
            }
            rt.update(0, 0).unwrap();
            let vm = rt.object(caller).unwrap().interpreter().unwrap();
            assert_eq!(
                vm.read(address, 0xe8).unwrap(),
                rt.host()
                    .message_defaults
                    .as_ref()
                    .unwrap()
                    .configuration(TextEncoding::Cp932)
                    .unwrap()
            );
            assert_eq!(vm.read(address - 4, 4).unwrap(), [0xa5; 4]);
            assert_eq!(vm.read(address + 0xe8, 4).unwrap(), [0xa5; 4]);
            let config = configuration(TextEncoding::Cp932, true);
            rt.object_mut(caller)
                .unwrap()
                .interpreter_mut()
                .unwrap()
                .write(address, &config)
                .unwrap();
            rt.send_message(0, caller, [0; 4]).unwrap();
            rt.dispatch_command(0, command(text, 47, 1)).unwrap();
            rt.send_message(0, caller, [0; 4]).unwrap();
            let vm = rt.object(caller).unwrap().interpreter().unwrap();
            for (at, value) in [(0, u32::MAX), (4, 1), (12, 1)] {
                assert_eq!(vm.read(at, 4).unwrap(), value.to_le_bytes());
            }
            assert_eq!(
                rt.drawing().target.as_ref().unwrap().pixel(3, 4),
                Some(0xff112233)
            );
            assert_eq!(rt.drawing().target.as_ref().unwrap().pixel(7, 4), Some(0));
            rt.dispatch_command(0, command(caller, 163, 0)).unwrap();
            rt.update(10, 0).unwrap();
            assert_eq!(rt.dispatch_command(0, command(text, 460, 0)).unwrap(), 1);
            rt.update(11, 0).unwrap();
            assert_eq!(rt.dispatch_command(0, command(text, 460, 0)).unwrap(), 0);
            assert_eq!(
                rt.drawing().target.as_ref().unwrap().pixel(7, 4),
                Some(0xff112233)
            );
            rt.send_message(0, caller, [0; 4]).unwrap();
            let vm = rt.object(caller).unwrap().interpreter().unwrap();
            for (at, value) in [(20, u32::MAX), (24, u32::MAX), (28, 0)] {
                assert_eq!(vm.read(at, 4).unwrap(), value.to_le_bytes());
            }
            assert_eq!(
                rt.drawing().target.as_ref().unwrap().pixel(11, 4),
                Some(0xff112233)
            );
            let mut frame = RenderTarget::new([32, 24]).unwrap();
            rt.render_frame(
                &mut frame,
                &Projection::default(),
                *Transform::default().matrix(),
                TextureFilter::Point,
            )
            .unwrap();
            assert!(
                frame
                    .tiles()
                    .iter()
                    .flatten()
                    .any(|t| t.pixels().chunks_exact(4).any(|p| p[3] != 0))
            );
            rt.send_message(0, caller, [0; 4]).unwrap();
            let vm = rt.object(caller).unwrap().interpreter().unwrap();
            assert_eq!(vm.read(36, 4).unwrap(), u32::MAX.to_le_bytes());
            assert_eq!(vm.read(40, 4).unwrap(), 0xdeadbeefu32.to_le_bytes());
            assert!(vm.stack_bytes().is_empty());
            assert_eq!(rt.drawing().target.as_ref().unwrap().pixel(3, 4), Some(0));
        }
    }
}

#[test]
fn runtime_routes_both_encodings_through_segment_playback_canvas_and_frame() {
    for (encoding, kind, shift, text) in [
        (
            TextEncoding::Cp932,
            kind::STRING_PLANE,
            0,
            vec![b'A', b'B', 0],
        ),
        (
            TextEncoding::Unicode,
            kind::STRING_PLANE_UTF8,
            21,
            "あB\0".as_bytes().to_vec(),
        ),
    ] {
        let mut rt = Runtime::new(
            0,
            kind::ROOT,
            Box::new(BaseObject::new()),
            State::new(0),
            MessageFactory {
                fallback: GraphicsFactory { fallback: Reject },
            },
        );
        rt.set_fonts(Fonts);
        rt.host_mut().message_time_scale = Some(10);
        rt.drawing_mut().enabled = true;
        rt.drawing_mut().active = true;
        rt.drawing_mut().target = Some(
            RenderTarget::from_tiles(
                [8; 2],
                [4, 3],
                vec![Some(Surface::new([8; 2]).unwrap()); 12],
            )
            .unwrap(),
        );
        let id = rt.create(0, kind, b"text", b"").unwrap();
        let mut config = configuration(encoding, true);
        rt.dispatch_command_with_buffers(
            0,
            command(id, 456 + shift, 0),
            &mut CommandBuffers {
                data1: Some(&mut config),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(rt.drawables().get(id).is_some());
        rt.dispatch_command(0, command(id, 47, 1)).unwrap();
        let mut text = text;
        rt.dispatch_command_with_buffers(
            0,
            command(id, 458 + shift, 0),
            &mut CommandBuffers {
                data1: Some(&mut text),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            rt.dispatch_command(0, command(id, 460 + shift, 0)).unwrap(),
            u32::MAX
        );
        rt.drawing_mut().mode = 1;
        rt.dispatch_command(0, command(id, 463 + shift, 0)).unwrap();
        assert_eq!(
            rt.dispatch_command(0, command(id, 460 + shift, 0)).unwrap(),
            u32::MAX
        );
        rt.drawing_mut().mode = 0;
        rt.dispatch_command(0, command(id, 463 + shift, 0)).unwrap();
        rt.update(10, 0).unwrap();
        assert_eq!(
            rt.dispatch_command(0, command(id, 460 + shift, 0)).unwrap(),
            1
        );
        rt.update(11, 0).unwrap();
        assert_eq!(
            rt.drawing().target.as_ref().unwrap().pixel(3, 4),
            Some(0xff11_2233)
        );
        assert_eq!(
            rt.dispatch_command(0, command(id, 460 + shift, 0)).unwrap(),
            0
        );
        rt.update(12, 0).unwrap();
        assert_eq!(
            rt.dispatch_command(0, command(id, 460 + shift, 0)).unwrap(),
            0
        );
        assert_eq!(
            rt.drawing().target.as_ref().unwrap().pixel(7, 4),
            Some(0xff11_2233)
        );
        let mut frame = RenderTarget::new([32, 24]).unwrap();
        rt.render_frame(
            &mut frame,
            &Projection::default(),
            *Transform::default().matrix(),
            TextureFilter::Point,
        )
        .unwrap();
        assert!(
            frame
                .tiles()
                .iter()
                .flatten()
                .any(|t| t.pixels().chunks_exact(4).any(|p| p[3] != 0))
        );
        rt.dispatch_command(0, command(id, 462 + shift, 0)).unwrap();
        let mut tail = b"C\0".to_vec();
        rt.dispatch_command_with_buffers(
            0,
            command(id, 458 + shift, 0),
            &mut CommandBuffers {
                data1: Some(&mut tail),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            rt.dispatch_command(0, command(id, 460 + shift, 0)).unwrap(),
            u32::MAX
        );
        assert_eq!(
            rt.dispatch_command(0, command(id, 472 + shift, 0)).unwrap(),
            u32::MAX
        );
        rt.dispatch_command(0, command(id, 463 + shift, 1)).unwrap();
        rt.dispatch_command(0, command(id, 461 + shift, 0)).unwrap();
        assert_eq!(
            rt.dispatch_command(0, command(id, 460 + shift, 0)).unwrap(),
            0
        );
        rt.dispatch_command(0, command(id, 459 + shift, 0)).unwrap();
        assert_eq!(rt.drawing().target.as_ref().unwrap().pixel(3, 4), Some(0));
        let mut controls = b"A\\rB\\sCD\\i\0".to_vec();
        rt.dispatch_command_with_buffers(
            0,
            command(id, 458 + shift, 0),
            &mut CommandBuffers {
                data1: Some(&mut controls),
                ..Default::default()
            },
        )
        .unwrap();
        let unicode = encoding == TextEncoding::Unicode;
        assert_eq!(
            rt.dispatch_command(0, command(id, 469 + shift, 0)).unwrap(),
            if unicode { 3 } else { 2 }
        );
        assert_eq!(
            rt.object(id)
                .unwrap()
                .message_page()
                .unwrap()
                .layout()
                .cursor,
            Some([8, if unicode { 8 } else { 4 }])
        );
        rt.dispatch_command(0, command(id, 463 + shift, u32::MAX))
            .unwrap();
        rt.dispatch_command(0, command(id, 461 + shift, 0)).unwrap();
        assert_eq!(
            rt.drawing()
                .target
                .as_ref()
                .unwrap()
                .pixel(7, if unicode { 12 } else { 8 }),
            Some(0xff11_2233)
        );
        rt.destroy(id).unwrap();
        assert!(rt.drawables().get(id).is_none());
        rt.update(13, 0).unwrap();
        assert_eq!(rt.create(0, kind, b"replacement", b"").unwrap(), id);
    }
}

#[test]
fn glyph_styles_and_encoding_survive_append_shift_and_reconfiguration() {
    use std::{cell::RefCell, rc::Rc};

    #[derive(Default)]
    struct Requests {
        measured: Vec<(char, FontRequest)>,
        drawn: Vec<(char, FontRequest)>,
    }
    struct StyledFonts(Rc<RefCell<Requests>>);
    impl FontServices for StyledFonts {
        fn validate(&mut self, request: &FontRequest) -> Result<()> {
            Fonts.validate(request)
        }
        fn measure(&mut self, request: &FontRequest, c: char, _: u32) -> Result<i32> {
            self.0.borrow_mut().measured.push((c, request.clone()));
            Ok(4)
        }
        fn rasterize(&mut self, request: &FontRequest, c: char, _: u32) -> Result<GlyphMask> {
            self.0.borrow_mut().drawn.push((c, request.clone()));
            let coverage = 16 + u8::from(request.weight == 700) * 16 + u8::from(request.italic) * 8;
            GlyphMask::new([1; 2], [1; 2], 4, vec![coverage])
        }
    }
    for encoding in [TextEncoding::Cp932, TextEncoding::Unicode] {
        for weight in [400, 700] {
            for reveal in [false, true] {
                let shift = if encoding == TextEncoding::Unicode {
                    21
                } else {
                    0
                };
                let requests = Rc::new(RefCell::new(Requests::default()));
                let mut rt = Runtime::new(
                    0,
                    kind::ROOT,
                    Box::new(BaseObject::new()),
                    State::new(0),
                    MessageFactory {
                        fallback: GraphicsFactory { fallback: Reject },
                    },
                );
                rt.set_fonts(StyledFonts(requests.clone()));
                rt.host_mut().message_time_scale = Some(10);
                rt.drawing_mut().enabled = true;
                rt.drawing_mut().active = true;
                rt.drawing_mut().target = Some(RenderTarget::new([32, 24]).unwrap());
                let object_kind = if shift == 0 {
                    kind::STRING_PLANE
                } else {
                    kind::STRING_PLANE_UTF8
                };
                let id = rt.create(0, object_kind, b"styled", b"").unwrap();
                let mut config = configuration(encoding, true);
                let extra = if shift == 0 { 0 } else { 0x40 };
                set(&mut config, 0xc4 + extra, weight);
                set(&mut config, 4, u32::from(reveal));
                set(&mut config, 0xd4 + extra, 4);
                let send = |rt: &mut Runtime<_>, code, value, data: Option<&mut [u8]>| {
                    rt.dispatch_command_with_buffers(
                        0,
                        command(id, code, value),
                        &mut CommandBuffers {
                            data1: data,
                            ..Default::default()
                        },
                    )
                    .unwrap();
                };
                send(&mut rt, 456 + shift, 0, Some(&mut config));
                send(&mut rt, 47, 1, None);
                send(
                    &mut rt,
                    458 + shift,
                    0,
                    Some(&mut b"A\\tbi;\\$66;\\ti;G\0".to_vec()),
                );
                send(&mut rt, 461 + shift, 0, None);
                send(&mut rt, 458 + shift, 0, Some(&mut b"C\0".to_vec()));
                send(&mut rt, 461 + shift, 0, None);
                let initial = [
                    ('A', 400, false, encoding),
                    ('B', 700, true, TextEncoding::Unicode),
                    ('G', 400, true, encoding),
                    ('C', 400, true, encoding),
                ];
                let drawn = || {
                    requests
                        .borrow()
                        .drawn
                        .iter()
                        .map(|(c, request)| (*c, request.weight, request.italic, request.encoding))
                        .collect::<Vec<_>>()
                };
                assert_eq!(drawn(), initial);
                let alpha = if weight == 700 { 126 } else { 63 };
                assert_eq!(
                    rt.drawing().target.as_ref().unwrap().pixel(3, 4),
                    Some((alpha << 24) | 0x0011_2233)
                );
                send(&mut rt, 470 + shift, 1, None);
                assert_eq!(&drawn()[4..], initial);
                assert_eq!(
                    rt.drawing().target.as_ref().unwrap().pixel(3, 5),
                    Some((alpha << 24) | 0x0011_2233)
                );
                send(&mut rt, 459 + shift, 0, None);
                send(
                    &mut rt,
                    458 + shift,
                    0,
                    Some(&mut b"D\\tb;\\$69;\\t;F\0".to_vec()),
                );
                send(&mut rt, 461 + shift, 0, None);
                let reset = [
                    ('D', 400, false, encoding),
                    ('E', 700, false, TextEncoding::Unicode),
                    ('F', 400, false, encoding),
                ];
                assert_eq!(&drawn()[8..], reset);
                send(&mut rt, 457 + shift, 0, Some(&mut config));
                send(&mut rt, 461 + shift, 0, None);
                assert_eq!(&drawn()[11..], reset);
                assert!(requests.borrow().measured.iter().all(|(c, request)| {
                    request.encoding
                        == if matches!(c, 'B' | 'E') {
                            TextEncoding::Unicode
                        } else {
                            encoding
                        }
                        && request.weight == weight
                        && !request.italic
                }));
            }
        }
    }
}

struct TestHost {
    drawings: Drawables,
    fonts: Fonts,
    submissions: Vec<Rect>,
    translation: katze_system2::message::TextTranslation,
    image: Vec<u8>,
}
impl Host for TestHost {
    fn call(&mut self, _: u32, _: &[u8], _: &mut Interpreter) -> Result<NativeReturn> {
        unreachable!()
    }
    fn fonts(&mut self) -> Option<&mut dyn FontServices> {
        Some(&mut self.fonts)
    }
    fn image_data(&self, handle: u32) -> Result<&[u8]> {
        assert_eq!(handle, 1);
        Ok(&self.image)
    }
    fn text_translation(&mut self) -> Option<&mut katze_system2::message::TextTranslation> {
        Some(&mut self.translation)
    }
    fn message_time_scale(&self) -> Option<u32> {
        Some(10)
    }
    fn next_task_child(&self, _: Option<u32>) -> Result<Option<u32>> {
        Ok(None)
    }
    fn drawables(&mut self) -> Option<&mut Drawables> {
        Some(&mut self.drawings)
    }
    fn canvas_layout(&self) -> Result<Option<katze_system2::graphics::CanvasLayout>> {
        Ok(Some(katze_system2::graphics::CanvasLayout::new(
            [32, 24],
            [1; 2],
            [32, 24],
        )?))
    }
    fn submit_message(&mut self, _: &Surface, rect: Rect, _: [i32; 2]) -> Result<bool> {
        self.submissions.push(rect);
        Ok(false)
    }
    fn dispatch_task_command(
        &mut self,
        _: Command,
        _: &mut CommandBuffers<'_>,
        output: &mut u32,
    ) -> Result<bool> {
        *output = 0;
        Ok(true)
    }
}
fn send(
    object: &mut MessageObject,
    host: &mut TestHost,
    code: u32,
    b: u32,
    buffer: Option<&mut [u8]>,
) -> u32 {
    let mut output = 0xdead_beef;
    let result = object
        .dispatch_command_with_buffers(
            kind::STRING_PLANE,
            &command(1, code, b),
            &mut CommandBuffers {
                data1: buffer,
                ..Default::default()
            },
            &mut output,
            host,
            4096,
        )
        .unwrap();
    assert!(result.done);
    assert!(!result.propagate);
    output
}

#[test]
fn message_translation_preserves_controls_and_rejects_old_results() {
    use std::sync::Arc;

    let mut host = TestHost {
        drawings: Drawables::default(),
        fonts: Fonts,
        submissions: Vec::new(),
        translation: Default::default(),
        image: Vec::new(),
    };
    let mut object = MessageObject::new(1, TextEncoding::Unicode);
    host.translation
        .configure(true, [(Arc::from("first"), Arc::from("開場"))].into());
    send(
        &mut object,
        &mut host,
        477,
        0,
        Some(&mut configuration(TextEncoding::Unicode, true)),
    );
    let mut text = b"first\\nsecond\\w4;third[base/ruby]\0".to_vec();
    send(&mut object, &mut host, 479, 0, Some(&mut text));
    assert_eq!(
        object.display().unwrap().page().source(),
        "開場\\nsecond\\w4;third[base/ruby]"
    );
    let second = host.translation.peek().unwrap().clone();
    assert_eq!(&*second.source, "second");
    host.translation.consume();
    let third = host.translation.peek().unwrap().clone();
    assert_eq!(&*third.source, "third");
    host.translation.consume();
    assert!(host.translation.peek().is_none());
    assert!(
        host.translation
            .complete(second.id, Some(Arc::from("一段新對話")))
    );
    object.update_body(&mut host, 1, 4096).unwrap();
    assert_eq!(
        object.display().unwrap().page().source(),
        "開場\\n一段新對話\\w4;third[base/ruby]"
    );
    assert!(
        host.translation
            .complete(third.id, Some(Arc::from("末尾[註]")))
    );
    object.update_body(&mut host, 1, 4096).unwrap();
    assert_eq!(
        object.display().unwrap().page().source(),
        "開場\\n一段新對話\\w4;末尾\\[註\\][base/ruby]"
    );
    let mut text = b"later\0".to_vec();
    send(&mut object, &mut host, 479, 0, Some(&mut text));
    let old = host.translation.peek().unwrap().clone();
    host.translation.configure(false, Default::default());
    assert!(!host.translation.complete(old.id, Some(Arc::from("stale"))));
    object.update_body(&mut host, 1, 4096).unwrap();
    assert!(object.display().unwrap().page().source().ends_with("later"));
}

#[test]
fn character_sets_keep_byte_removal_rules_and_survive_clear_and_reconfiguration() {
    fn lines(object: &mut MessageObject, host: &mut TestHost, shift: u32) -> Vec<String> {
        send(object, host, 469 + shift, 0, None);
        let mut lines = std::collections::BTreeMap::<u32, String>::new();
        for entry in &object.display().unwrap().page().layout().entries {
            if let katze_system2::message::AtomKind::Character(character) = entry.kind {
                lines.entry(entry.line).or_default().push(character);
            }
        }
        lines.into_values().collect()
    }
    for (encoding, shift) in [(TextEncoding::Cp932, 0), (TextEncoding::Unicode, 21)] {
        let mut host = TestHost {
            drawings: Drawables::default(),
            fonts: Fonts,
            submissions: Vec::new(),
            translation: Default::default(),
            image: Vec::new(),
        };
        let mut object = MessageObject::new(1, encoding);
        assert_eq!(
            send(&mut object, &mut host, 471 + shift, 0, None),
            0xdead_beef
        );
        let mut symbol = *b"C\0";
        let mut text = *b"ABC\0";
        let mut removal = *b"CZ\0";
        let mut config = configuration(encoding, false);
        set(&mut config, 8, 9);
        set(&mut config, 0x6c, 1);
        send(&mut object, &mut host, 456 + shift, 0, Some(&mut config));
        send(&mut object, &mut host, 474 + shift, 0, None);
        send(&mut object, &mut host, 471 + shift, 0, Some(&mut symbol));
        send(&mut object, &mut host, 458 + shift, 0, Some(&mut text));
        assert_eq!(lines(&mut object, &mut host, shift), ["A", "BC"]);

        send(&mut object, &mut host, 468 + shift, 0, Some(&mut removal));
        send(&mut object, &mut host, 457 + shift, 0, Some(&mut config));
        assert_eq!(lines(&mut object, &mut host, shift), ["A", "BC"]);
        send(&mut object, &mut host, 468 + shift, 0, Some(&mut symbol));
        assert_eq!(lines(&mut object, &mut host, shift), ["A", "BC"]);
        send(&mut object, &mut host, 457 + shift, 0, Some(&mut config));
        assert_eq!(lines(&mut object, &mut host, shift), ["AB", "C"]);

        send(&mut object, &mut host, 471 + shift, 0, Some(&mut symbol));
        for reset in [459, 456] {
            send(&mut object, &mut host, reset + shift, 0, Some(&mut config));
            send(&mut object, &mut host, 458 + shift, 0, Some(&mut text));
            assert_eq!(lines(&mut object, &mut host, shift), ["A", "BC"]);
        }
        send(&mut object, &mut host, 474 + shift, 0, None);
        send(&mut object, &mut host, 457 + shift, 0, Some(&mut config));
        assert_eq!(lines(&mut object, &mut host, shift), ["AB", "C"]);
    }
}

#[test]
fn shifts_redraw_completed_glyphs_preserve_pending_text_and_keep_absolute_offsets() {
    use katze_system2::message::GlyphState;
    for (encoding, shift, extra) in [
        (TextEncoding::Cp932, 0, 0),
        (TextEncoding::Unicode, 21, 0x40),
    ] {
        for reveal in [false, true] {
            let mut host = TestHost {
                drawings: Drawables::default(),
                fonts: Fonts,
                submissions: Vec::new(),
                translation: Default::default(),
                image: Vec::new(),
            };
            let mut object = MessageObject::new(1, encoding);
            assert_eq!(
                send(&mut object, &mut host, 470 + shift, 3, None),
                0xdead_beef
            );
            let mut config = configuration(encoding, true);
            set(&mut config, 4, u32::from(reveal));
            set(&mut config, 0xd4 + extra, 8);
            send(&mut object, &mut host, 456 + shift, 0, Some(&mut config));
            assert_eq!(send(&mut object, &mut host, 460 + shift, 0, None), 0);
            send(&mut object, &mut host, 47, 1, None);
            let mut text = *b"ABC\0";
            send(&mut object, &mut host, 458 + shift, 0, Some(&mut text));
            for code in [460, 472] {
                assert_eq!(
                    send(&mut object, &mut host, code + shift, 0, None),
                    u32::MAX
                );
            }
            assert!(object.display().unwrap().page().layout().entries.is_empty());
            send(&mut object, &mut host, 469 + shift, 0, None);
            send(&mut object, &mut host, 463 + shift, u32::MAX, None);
            if reveal {
                for now in [20, 21] {
                    object.state().1.update(now);
                    object.update_body(&mut host, 0, 4096).unwrap();
                }
            }
            let page = object.display().unwrap().page();
            let states: Vec<_> = (0..3).map(|i| page.glyph_state(i).unwrap()).collect();
            assert_eq!(states[0], GlyphState::Complete);
            assert_eq!(states.contains(&GlyphState::Revealing), reveal);
            let cursor = page.layout().cursor;
            let positions: Vec<_> = page
                .layout()
                .entries
                .iter()
                .map(|entry| entry.position)
                .collect();
            let playback = (
                object.playback_time(),
                object.segment_limit(),
                object.active(),
            );
            host.submissions.clear();
            send(&mut object, &mut host, 470 + shift, 3, None);
            let display = object.display().unwrap();
            let page = display.page();
            assert_eq!(page.layout().cursor, cursor);
            for (i, position) in positions.iter().enumerate() {
                assert_eq!(page.glyph_state(i), Some(states[i]));
                assert_eq!(
                    page.layout().entries[i].position,
                    [position[0], position[1] + 3]
                );
            }
            assert_eq!(
                (
                    object.playback_time(),
                    object.segment_limit(),
                    object.active()
                ),
                playback
            );
            assert_eq!(host.submissions, [Rect::from_xywh(0, 0, 24, 12)]);
            assert_ne!(display.surface().pixel(1, 4), Some(0));
            if let Some(source) = display.source_surface() {
                assert!(source.pixels().iter().all(|&byte| byte == 0));
            }
            let mut pending = *b"D\0";
            send(&mut object, &mut host, 458 + shift, 0, Some(&mut pending));
            send(&mut object, &mut host, 470 + shift, 7, None);
            assert!(object.display().unwrap().page().is_dirty());
            assert_eq!(object.display().unwrap().page().layout().entries.len(), 3);
            assert!(!object.complete_snapshot());
            assert_eq!(send(&mut object, &mut host, 460 + shift, 0, None), u32::MAX);
            for reset in [459, 456] {
                send(&mut object, &mut host, reset + shift, 0, Some(&mut config));
                send(&mut object, &mut host, 458 + shift, 0, Some(&mut pending));
                send(&mut object, &mut host, 469 + shift, 0, None);
                assert_eq!(
                    object.display().unwrap().page().layout().entries[0].position[1],
                    7
                );
            }
        }
    }
}

#[test]
fn task_keeps_snapshot_separate_from_completion_and_reconfigures_without_resetting_clock() {
    let mut host = TestHost {
        drawings: Drawables::default(),
        fonts: Fonts,
        submissions: Vec::new(),
        translation: Default::default(),
        image: Vec::new(),
    };
    let mut object = MessageObject::new(1, TextEncoding::Cp932);
    let mut config = configuration(TextEncoding::Cp932, true);
    send(&mut object, &mut host, 456, 0, Some(&mut config));
    send(&mut object, &mut host, 47, 1, None);
    let mut text = b"AB\0".to_vec();
    send(&mut object, &mut host, 458, 0, Some(&mut text));
    assert!(!object.complete_snapshot());
    send(&mut object, &mut host, 463, 0, None);
    assert!(!object.complete_snapshot());
    send(&mut object, &mut host, 95, 123, None);
    object.state().1.update(10);
    object.update_body(&mut host, 0, 4096).unwrap();
    assert_eq!(object.playback_time(), 10);
    assert_eq!(send(&mut object, &mut host, 460, 0, None), 1);
    object.state().1.update(11);
    object.update_body(&mut host, 0, 4096).unwrap();
    assert_eq!(send(&mut object, &mut host, 5, 0, None), 123);
    assert!(object.complete_snapshot());
    assert!(!object.active());
    assert_eq!(object.playback_time(), 11);
    send(&mut object, &mut host, 467, 20, None);
    let mut pending = b"C\0".to_vec();
    send(&mut object, &mut host, 458, 0, Some(&mut pending));
    set(&mut config, 0x74, 100);
    set(&mut config, 0xe4, 0);
    let before_reconfigure = host.submissions.len();
    send(&mut object, &mut host, 457, 0, Some(&mut config));
    assert_eq!(host.submissions.len(), before_reconfigure + 1);
    assert_eq!(object.playback_time(), 11);
    assert_eq!(object.display().unwrap().page().source(), "ABC");
    assert_eq!(object.display().unwrap().page().speed(), 20);
    assert_eq!(send(&mut object, &mut host, 460, 0, None), 2);
    let submissions = host.submissions.len();
    send(&mut object, &mut host, 461, 0, None);
    assert_eq!(send(&mut object, &mut host, 460, 0, None), 0);
    assert!(!object.complete_snapshot());
    assert_eq!(host.submissions.len(), submissions);
    assert!(object.display().unwrap().dirty_rectangle().is_some());
    set(&mut config, 0, 0);
    send(&mut object, &mut host, 456, 0, Some(&mut config));
    assert_eq!(object.display().unwrap().page().source(), "");
    assert!(host.drawings.get(1).is_none());
    send(&mut object, &mut host, 459, 0, None);
    assert_eq!(object.playback_time(), 0);
    assert_eq!(object.segment_limit(), 0);
    assert!(!object.complete_snapshot());
    assert_eq!(send(&mut object, &mut host, 460, 0, None), u32::MAX);
}

#[test]
fn user_glyph_commands_retain_sources_across_clear_and_rebuild_mappings_on_configuration() {
    use std::io::Write;
    fn frame(id: u32) -> Vec<u8> {
        let literals = [
            0x50, 0x55, 0x5a, 0x59, 0xaa, 0xf0, 0x49, 0x55, 0xb1, 0x22, 0xaa, 0xb0, 0x8d, 0xaa,
            0x1b, 0xd3, 0xff, 0xcf, 0x22, 0xaf, 0xff, 0x50,
        ];
        let compress = |bytes: &[u8]| {
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            z.write_all(bytes).unwrap();
            z.finish().unwrap()
        };
        let data = compress(&literals);
        let commands = compress(&[0x61, 0x40, 0x96, 1]);
        let mut out = b"HG-3".to_vec();
        for word in [12u32, 0x300, 0, id] {
            out.extend(word.to_le_bytes());
        }
        out.extend(b"stdinfo\0");
        for word in [56u32, 40, 1, 1, 32, 0, 0, 1, 1, 0, 0, 0] {
            out.extend(word.to_le_bytes());
        }
        out.extend(b"img0000\0");
        for word in [
            0,
            24 + data.len() as u32 + commands.len() as u32,
            0,
            1,
            data.len() as u32,
            literals.len() as u32,
            commands.len() as u32,
            4,
        ] {
            out.extend(word.to_le_bytes());
        }
        out.extend(data);
        out.extend(commands);
        out
    }
    for (encoding, shift, text, key) in [
        (TextEncoding::Cp932, 0, vec![0x82, 0xa0, 0], 0x82a0),
        (TextEncoding::Cp932, 0, b"\\$0x3042;\0".to_vec(), 0x3042),
        (
            TextEncoding::Unicode,
            21,
            "あ\0".as_bytes().to_vec(),
            0x3042,
        ),
    ] {
        let mut host = TestHost {
            drawings: Drawables::default(),
            fonts: Fonts,
            submissions: Vec::new(),
            translation: Default::default(),
            image: frame(7),
        };
        let mut object = MessageObject::new(1, encoding);
        let mut config = configuration(encoding, false);
        send(&mut object, &mut host, 456 + shift, 0, Some(&mut config));
        send(&mut object, &mut host, 47, 1, None);
        send(&mut object, &mut host, 464 + shift, 1, None);
        let mapping = Command {
            code: 465 + shift,
            data: [key, 7, 0],
            ..command(1, 0, 0)
        };
        object
            .dispatch_command_with_buffers(
                kind::STRING_PLANE,
                &mapping,
                &mut CommandBuffers::default(),
                &mut 0,
                &mut host,
                4096,
            )
            .unwrap();
        host.image = frame(8);
        let draw = |object: &mut MessageObject, host: &mut TestHost| {
            send(object, host, 459 + shift, 0, None);
            send(object, host, 458 + shift, 0, Some(&mut text.clone()));
            send(object, host, 461 + shift, 0, None);
            object.display().unwrap().surface().pixels().to_vec()
        };
        let first = draw(&mut object, &mut host);
        assert_eq!(&first[(24 + 1) * 4..(24 + 2) * 4], [11, 22, 33, 44]);
        send(&mut object, &mut host, 457 + shift, 0, Some(&mut config));
        assert_eq!(draw(&mut object, &mut host), first);
        send(&mut object, &mut host, 464 + shift, 1, None);
        assert_eq!(draw(&mut object, &mut host), first);
        send(&mut object, &mut host, 457 + shift, 0, Some(&mut config));
        assert!(draw(&mut object, &mut host).iter().all(|&b| b == 0));
    }
}

#[test]
fn text_window_natives_render_independent_colors_and_resume_timed_pages() {
    struct WindowPrograms;
    impl ProgramLoader for WindowPrograms {
        fn load(&mut self, name: &[u8]) -> Result<Option<Program>> {
            let mut code = Vec::new();
            let mut call = |index: u32, args: &[u32]| {
                for &value in args {
                    code.extend([0x25, 3]);
                    code.extend(value.to_le_bytes());
                }
                code.extend([0x2b, 3]);
                code.extend(index.to_le_bytes());
                code.push(3);
                code.extend((args.len() as u32 * 4).to_le_bytes());
            };
            call(123u32, &[1, 64, 160]);
            call(557, &[1, 0xff00_0000]);
            call(124, &[1, 224]);
            call(65, &[]);
            call(125, &[1]);
            call(418, &[1, 64, 160, 192]);
            call(124, &[1, 240]);
            call(65, &[]);
            let mut data = vec![0; 512];
            for (i, value) in [
                2u32,
                3,
                24,
                16,
                4,
                1,
                6,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                16,
                0xff33_2211,
                u32::from(name == b"timed"),
                3,
                0,
                1,
                0,
                0,
                0,
            ]
            .into_iter()
            .enumerate()
            {
                set(&mut data, 64 + i * 4, value);
            }
            data[224..226].copy_from_slice(b"AB");
            data[240..242].copy_from_slice(b"CD");
            Ok(Some(Program::from_code(&code, data, 128)?))
        }
    }
    for budget in [1, 4096] {
        for timed in [false, true] {
            let mut rt = Runtime::new(
                0,
                kind::ROOT,
                Box::new(BaseObject::new()),
                State::new(0),
                MessageFactory {
                    fallback: KcsFactory::new(WindowPrograms),
                },
            );
            rt.set_budget(budget, 1 << 20);
            rt.set_fonts(Fonts);
            rt.host_mut().message_defaults = Some(MessageDefaults {
                font_name: vec![84],
                glyph_parameter: Some(0),
                ..Default::default()
            });
            rt.drawing_mut().enabled = true;
            rt.drawing_mut().active = true;
            rt.drawing_mut().target = Some(RenderTarget::new([32, 24]).unwrap());
            let window = rt.create(0, kind::TEXT_WINDOW, b"text", b"").unwrap();
            assert_eq!(window, 1);
            let caller = rt
                .create(
                    0,
                    kind::ORDINARY,
                    if timed { b"timed" } else { b"instant" },
                    b"",
                )
                .unwrap();
            rt.update(100, 1).unwrap();
            rt.dispatch_command(0, command(caller, 163, 0)).unwrap();
            let pixel =
                |rt: &Runtime<_>, x, y| rt.drawing().target.as_ref().unwrap().pixel(x, y).unwrap();
            assert_eq!(pixel(&rt, 3, 4), if timed { 0 } else { 0xff11_2233 });
            let mut marker = Surface::new([1, 1]).unwrap();
            marker.clear(0xffab_cdef);
            rt.drawing_mut()
                .copy_surface(&marker, marker.bounds(), [25, 18]);
            rt.dispatch_command(0, command(window, 47, 1)).unwrap();
            if timed {
                assert_eq!(rt.dispatch_command(0, command(window, 109, 0)).unwrap(), 0);
                rt.update(101, 1).unwrap();
                assert_eq!(pixel(&rt, 3, 4), 0xff11_2233);
                assert_eq!(pixel(&rt, 8, 4), 0);
                rt.update(103, 1).unwrap();
                assert_eq!(pixel(&rt, 25, 18), 0xffab_cdef);
            } else {
                assert_eq!(pixel(&rt, 25, 18), 0);
            }
            assert_eq!(pixel(&rt, 8, 4), 0xff11_2233);
            assert_eq!(rt.dispatch_command(0, command(window, 109, 0)).unwrap(), 1);
            rt.dispatch_command(0, command(caller, 162, 1)).unwrap();
            rt.update(105, 1).unwrap();
            rt.dispatch_command(0, command(caller, 163, 0)).unwrap();
            assert_eq!(pixel(&rt, 3, 4), if timed { 0 } else { 0xff11_2233 });
            rt.dispatch_command(0, command(window, 47, 1)).unwrap();
            rt.update(109, 1).unwrap();
            assert_eq!(pixel(&rt, 3, 4), 0xff11_2233);
            assert_eq!(pixel(&rt, 8, 4), 0xff11_2233);
            assert_eq!(rt.dispatch_command(0, command(window, 109, 0)).unwrap(), 1);
            assert!(
                rt.object(caller)
                    .unwrap()
                    .interpreter()
                    .unwrap()
                    .stack_bytes()
                    .is_empty()
            );
            rt.destroy(window).unwrap();
            assert!(rt.drawables().get(window).is_none());
        }
    }
}

#[test]
fn text_window_controls_reveal_segments_and_preserve_literal_mode() {
    struct Controls(Program);
    impl ProgramLoader for Controls {
        fn load(&mut self, _: &[u8]) -> Result<Option<Program>> {
            Ok(Some(self.0.clone()))
        }
    }
    fn instruction(code: &mut Vec<u8>, opcode: u8, values: &[u32]) {
        code.push(opcode);
        for value in values {
            code.push(3);
            code.extend(value.to_le_bytes());
        }
    }
    fn call(code: &mut Vec<u8>, native: u32, args: &[u32]) {
        for &arg in args {
            instruction(code, 0x25, &[arg]);
        }
        instruction(code, 0x2b, &[native, args.len() as u32 * 4]);
    }
    fn query(code: &mut Vec<u8>, address: u32) {
        call(code, 129, &[1]);
        instruction(code, 0x26, &[address]);
    }
    let mut code = Vec::new();
    instruction(&mut code, 0x25, &[0xdeadbeef]);
    call(&mut code, 123, &[1, 64, 160]);
    call(&mut code, 126, &[1, 1, 3]);
    call(&mut code, 127, &[1, 2]);
    call(&mut code, 128, &[1, 1]);
    call(&mut code, 131, &[1, 6]);
    call(&mut code, 124, &[1, 224]);
    call(&mut code, 132, &[1]);
    call(&mut code, 124, &[1, 240]);
    call(&mut code, 132, &[1]);
    call(&mut code, 124, &[1, 256]);
    query(&mut code, 0);
    call(&mut code, 65, &[]);
    call(&mut code, 133, &[1, 0]);
    query(&mut code, 4);
    call(&mut code, 65, &[]);
    query(&mut code, 8);
    call(&mut code, 133, &[1, 1]);
    call(&mut code, 65, &[]);
    query(&mut code, 12);
    call(&mut code, 126, &[1, 1, u32::MAX]);
    call(&mut code, 130, &[1]);
    call(&mut code, 133, &[1, u32::MAX]);
    call(&mut code, 130, &[1]);
    query(&mut code, 16);
    call(&mut code, 65, &[]);
    call(&mut code, 125, &[1]);
    call(&mut code, 126, &[1, 0, 0]);
    call(&mut code, 127, &[1, 0]);
    call(&mut code, 128, &[1, 0]);
    call(&mut code, 131, &[1, 10]);
    call(&mut code, 124, &[1, 272]);
    query(&mut code, 20);
    call(&mut code, 585, &[1, 0xff665544]);
    call(&mut code, 65, &[]);
    call(&mut code, 125, &[1]);
    call(&mut code, 128, &[1, 1]);
    call(&mut code, 456, &[1, 2]);
    call(&mut code, 599, &[1, 6, 8, 10, 12, 14]);
    call(&mut code, 131, &[1, 6]);
    call(&mut code, 124, &[1, 288]);
    call(&mut code, 65, &[]);
    call(&mut code, 125, &[1]);
    call(&mut code, 456, &[1, 0]);
    call(&mut code, 131, &[1, 6]);
    call(&mut code, 124, &[1, 288]);
    call(&mut code, 65, &[]);
    let mut data = vec![0; 384];
    for (slot, value) in [
        (2, 64),
        (3, 32),
        (4, 4),
        (5, 1),
        (6, 10),
        (7, 4),
        (15, 16),
        (16, 0xff33_2211),
    ] {
        set(&mut data, 64 + slot * 4, value);
    }
    data[224..228].copy_from_slice(b"A\\nB");
    data[240] = b'C';
    data[256] = b'D';
    data[272..274].copy_from_slice(b"\\n");
    let hanging_text = b"\x81\x75\\fss;A\\n\\fll;BC";
    data[288..288 + hanging_text.len()].copy_from_slice(hanging_text);
    let program = Program::from_code(&code, data, 128).unwrap();
    for budget in [1, 4096] {
        let mut rt = Runtime::new(
            0,
            kind::ROOT,
            Box::new(BaseObject::new()),
            State::new(0),
            MessageFactory {
                fallback: KcsFactory::new(Controls(program.clone())),
            },
        );
        rt.set_budget(budget, 1 << 20);
        rt.set_fonts(Fonts);
        rt.host_mut().message_defaults = Some(MessageDefaults {
            font_name: vec![84],
            glyph_parameter: Some(0),
            ..Default::default()
        });
        rt.drawing_mut().enabled = true;
        rt.drawing_mut().active = true;
        rt.drawing_mut().target = Some(RenderTarget::new([64, 32]).unwrap());
        let window = rt.create(0, kind::TEXT_WINDOW, b"text", b"").unwrap();
        let caller = rt.create(0, kind::ORDINARY, b"controls", b"").unwrap();
        let pixel =
            |rt: &Runtime<_>, x, y| rt.drawing().target.as_ref().unwrap().pixel(x, y).unwrap();
        rt.update(100, 1).unwrap();
        rt.dispatch_command(0, command(caller, 163, 0)).unwrap();
        rt.dispatch_command(0, command(window, 47, 1)).unwrap();
        rt.dispatch_command(0, command(caller, 162, 1)).unwrap();
        rt.update(100, 0).unwrap();
        rt.dispatch_command(0, command(caller, 163, 0)).unwrap();
        assert_eq!(pixel(&rt, 1, 1), 0);
        rt.update(101, 1).unwrap();
        assert_eq!(pixel(&rt, 1, 1), 0xff11_2233);
        assert_eq!(pixel(&rt, 1, 9), 0);
        rt.update(106, 1).unwrap();
        assert_eq!(pixel(&rt, 1, 9), 0xff11_2233);
        assert_eq!(pixel(&rt, 6, 9), 0);
        assert_eq!(rt.dispatch_command(0, command(window, 109, 0)).unwrap(), 1);
        rt.dispatch_command(0, command(caller, 162, 1)).unwrap();
        rt.update(107, 1).unwrap();
        rt.dispatch_command(0, command(caller, 163, 0)).unwrap();
        rt.update(108, 1).unwrap();
        assert_eq!(pixel(&rt, 6, 9), 0xff11_2233);
        assert_eq!(pixel(&rt, 11, 9), 0);
        assert_eq!(rt.dispatch_command(0, command(window, 109, 0)).unwrap(), 1);
        rt.dispatch_command(0, command(caller, 162, 1)).unwrap();
        rt.update(110, 1).unwrap();
        rt.dispatch_command(0, command(caller, 163, 0)).unwrap();
        assert_eq!(pixel(&rt, 11, 9), 0xff11_2233);
        rt.dispatch_command(0, command(caller, 162, 1)).unwrap();
        rt.update(111, 1).unwrap();
        rt.dispatch_command(0, command(caller, 163, 0)).unwrap();
        assert_eq!(pixel(&rt, 1, 1), 0xff11_2233);
        assert_eq!(pixel(&rt, 8, 1), 0xff11_2233);
        assert_eq!(pixel(&rt, 1, 9), 0);
        rt.dispatch_command(0, command(caller, 162, 1)).unwrap();
        rt.update(112, 1).unwrap();
        rt.dispatch_command(0, command(caller, 163, 0)).unwrap();
        assert_eq!(pixel(&rt, 1, 1), 0xff44_5566);
        assert_eq!(pixel(&rt, 7, 1), 0xff44_5566);
        assert_eq!(pixel(&rt, 7, 7), 0xff44_5566);
        assert_eq!(pixel(&rt, 16, 7), 0xff44_5566);
        assert_eq!(pixel(&rt, 1, 7), 0);
        rt.dispatch_command(0, command(caller, 162, 1)).unwrap();
        rt.update(113, 1).unwrap();
        rt.dispatch_command(0, command(caller, 163, 0)).unwrap();
        assert_eq!(pixel(&rt, 1, 7), 0xff44_5566);
        assert_eq!(pixel(&rt, 10, 7), 0xff44_5566);
        let vm = rt.object(caller).unwrap().interpreter().unwrap();
        assert_eq!(
            vm.read(0, 24)
                .unwrap()
                .chunks_exact(4)
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
                .collect::<Vec<_>>(),
            [1, 0, 1, 1, 1, 1]
        );
        assert_eq!(vm.stack_bytes(), 0xdeadbeefu32.to_le_bytes());
    }
}

#[test]
fn text_window_atlas_snapshots_survive_source_release_and_reconfiguration() {
    use std::{cell::RefCell, rc::Rc};
    struct RecordingFonts(Rc<RefCell<Vec<char>>>);
    impl FontServices for RecordingFonts {
        fn validate(&mut self, request: &FontRequest) -> Result<()> {
            Fonts.validate(request)
        }
        fn measure(&mut self, request: &FontRequest, character: char, size: u32) -> Result<i32> {
            Fonts.measure(request, character, size)
        }
        fn rasterize(
            &mut self,
            request: &FontRequest,
            character: char,
            size: u32,
        ) -> Result<GlyphMask> {
            self.0.borrow_mut().push(character);
            Fonts.rasterize(request, character, size)
        }
    }
    struct AtlasProgram(Program);
    impl ProgramLoader for AtlasProgram {
        fn load(&mut self, _: &[u8]) -> Result<Option<Program>> {
            Ok(Some(self.0.clone()))
        }
    }
    let mut code = vec![0x25, 3];
    code.extend(0xdeadbeefu32.to_le_bytes());
    let mut call = |index: u32, args: &[u32]| {
        for value in args {
            code.extend([0x25, 3]);
            code.extend(value.to_le_bytes());
        }
        code.extend([0x2b, 3]);
        code.extend(index.to_le_bytes());
        code.push(3);
        code.extend((args.len() as u32 * 4).to_le_bytes());
    };
    call(136, &[1, 0]);
    call(123, &[1, 64, 160]);
    call(134, &[1, u32::MAX, 232]);
    call(135, &[1, u32::MAX]);
    call(137, &[1, 0x12340041, 0, 0, 2, 2]);
    call(137, &[1, 65, 3, 3, 4, 4]);
    call(124, &[1, 224]);
    call(65, &[]);
    call(125, &[1]);
    call(136, &[1, 1]);
    call(136, &[1, 0]);
    call(117, &[1, 0, 0, 4, 4, 0xffabcdef]);
    call(114, &[1]);
    call(138, &[1, 3, 2]);
    call(124, &[1, 224]);
    call(139, &[1, 1]);
    call(138, &[1, 16, 10]);
    call(124, &[1, 224]);
    call(65, &[]);
    call(125, &[1]);
    call(123, &[1, 64, 160]);
    call(136, &[1, 0]);
    call(138, &[1, 2, 8]);
    call(124, &[1, 224]);
    call(136, &[1, 3]);
    call(114, &[3]);
    call(138, &[1, 14, 8]);
    call(124, &[1, 224]);
    call(65, &[]);
    let mut data = vec![0; 256];
    for (slot, value) in [
        (2, 64),
        (3, 32),
        (4, 4),
        (5, 1),
        (6, 6),
        (7, 4),
        (15, 16),
        (16, 0xff332211),
    ] {
        set(&mut data, 64 + slot * 4, value);
    }
    data[224] = b'A';
    data[232..236].copy_from_slice(b"%d\\\0");
    let program = Program::from_code(&code, data, 128).unwrap();
    for budget in [1, 4096] {
        let drawn = Rc::new(RefCell::new(Vec::new()));
        let mut rt = Runtime::new(
            0,
            kind::ROOT,
            Box::new(BaseObject::new()),
            State::new(0),
            MessageFactory {
                fallback: KcsFactory::new(AtlasProgram(program.clone())),
            },
        );
        rt.set_budget(budget, 1 << 20);
        rt.set_fonts(RecordingFonts(drawn.clone()));
        rt.host_mut().message_defaults = Some(MessageDefaults {
            font_name: vec![84],
            glyph_parameter: Some(0),
            ..Default::default()
        });
        rt.drawing_mut().enabled = true;
        rt.drawing_mut().active = true;
        rt.drawing_mut().target = Some(RenderTarget::new([64, 32]).unwrap());
        let window = rt.create(0, kind::TEXT_WINDOW, b"text", b"").unwrap();
        let caller = rt.create(0, kind::ORDINARY, b"atlas", b"").unwrap();
        for (handle, color) in [(1, 0xff765432), (3, 0xffabcdef)] {
            assert_eq!(rt.images_mut().create(caller, [4, 4]).unwrap(), handle);
            rt.images_mut()
                .get_mut(handle)
                .unwrap()
                .fill_rect_from_bottom(Rect::from_xywh(0, 0, 4, 4), color);
        }
        let pixel =
            |rt: &Runtime<_>, x, y| rt.drawing().target.as_ref().unwrap().pixel(x, y).unwrap();
        rt.update(100, 1).unwrap();
        rt.dispatch_command(0, command(caller, 163, 0)).unwrap();
        assert_eq!(&*drawn.borrow(), &['\u{3000}']);
        assert_eq!(pixel(&rt, 1, 1), 0xff112233);
        rt.dispatch_command(0, command(caller, 162, 1)).unwrap();
        rt.update(101, 1).unwrap();
        rt.dispatch_command(0, command(caller, 163, 0)).unwrap();
        assert!(rt.images().get(1).is_err());
        assert_eq!(pixel(&rt, 4, 5), 0xff765432);
        assert_eq!(pixel(&rt, 7, 5), 0xff765432);
        assert_eq!(pixel(&rt, 17, 7), 0xff765432);
        assert_eq!(pixel(&rt, 17, 13), 0);
        rt.dispatch_command(0, command(caller, 162, 1)).unwrap();
        rt.update(102, 1).unwrap();
        rt.dispatch_command(0, command(caller, 163, 0)).unwrap();
        assert!(rt.images().get(3).is_err());
        assert_eq!(pixel(&rt, 3, 11), 0xff765432);
        assert_eq!(pixel(&rt, 15, 11), 0xffabcdef);
        assert_eq!(pixel(&rt, 4, 5), 0);
        assert_eq!(&*drawn.borrow(), &['\u{3000}']);
        assert_eq!(
            rt.object(caller)
                .unwrap()
                .interpreter()
                .unwrap()
                .stack_bytes(),
            0xdeadbeefu32.to_le_bytes()
        );
        rt.destroy(window).unwrap();
        assert!(rt.drawables().get(window).is_none());
    }
}

#[test]
fn text_window_image_queries_share_live_pixels_and_release_replaced_wrappers() {
    struct QueryProgram(Program);
    impl ProgramLoader for QueryProgram {
        fn load(&mut self, _: &[u8]) -> Result<Option<Program>> {
            Ok(Some(self.0.clone()))
        }
    }
    fn instruction(code: &mut Vec<u8>, opcode: u8, values: &[u32]) {
        code.push(opcode);
        for value in values {
            code.push(3);
            code.extend(value.to_le_bytes());
        }
    }
    fn call(code: &mut Vec<u8>, native: u32, args: &[u32]) {
        for &arg in args {
            instruction(code, 0x25, &[arg]);
        }
        instruction(code, 0x2b, &[native, args.len() as u32 * 4]);
    }
    fn query(code: &mut Vec<u8>, target: u32, destination: u32) {
        call(code, 391, &[target]);
        instruction(code, 0x26, &[destination]);
    }
    let mut code = Vec::new();
    instruction(&mut code, 0x25, &[0xdeadbeef]);
    for (target, destination) in [(1, 0), (0, 16), (u32::MAX, 20), (2, 24)] {
        query(&mut code, target, destination);
    }
    call(&mut code, 123, &[1, 64, 160]);
    query(&mut code, 1, 4);
    query(&mut code, 1, 8);
    call(&mut code, 124, &[1, 224]);
    call(&mut code, 65, &[]);
    query(&mut code, 1, 12);
    call(&mut code, 124, &[1, 240]);
    call(&mut code, 65, &[]);
    call(&mut code, 125, &[1]);
    query(&mut code, 1, 28);
    call(&mut code, 65, &[]);
    call(&mut code, 124, &[1, 240]);
    query(&mut code, 1, 40);
    call(&mut code, 65, &[]);
    call(&mut code, 123, &[1, 64, 160]);
    query(&mut code, 1, 32);
    call(&mut code, 65, &[]);
    call(&mut code, 67, &[1]);
    query(&mut code, 1, 36);
    call(&mut code, 65, &[]);
    for budget in [1, 4096] {
        for channels in [3, 4] {
            let text_color = if channels == 3 {
                0xff102132
            } else {
                0xff112233
            };
            let marker = if channels == 3 {
                0xffefcdab
            } else {
                0xffabcdef
            };
            let retained_marker = if channels == 3 {
                0xff91bacc
            } else {
                0xffccba91
            };
            let mut data = vec![0; 256];
            for (slot, value) in [
                (2, 40),
                (3, 24),
                (4, channels),
                (5, 1),
                (6, 6),
                (15, 16),
                (16, 0xff332211),
            ] {
                set(&mut data, 64 + slot * 4, value);
            }
            data[224] = b'A';
            data[240] = b'B';
            let mut rt = Runtime::new(
                0,
                kind::ROOT,
                Box::new(BaseObject::new()),
                State::new(0),
                MessageFactory {
                    fallback: KcsFactory::new(QueryProgram(
                        Program::from_code(&code, data, 128).unwrap(),
                    )),
                },
            );
            rt.set_budget(budget, 1 << 20);
            rt.set_fonts(Fonts);
            rt.host_mut().message_defaults = Some(MessageDefaults {
                font_name: vec![84],
                glyph_parameter: Some(0),
                ..Default::default()
            });
            rt.drawing_mut().enabled = true;
            rt.drawing_mut().active = true;
            rt.drawing_mut().target = Some(RenderTarget::new([40, 24]).unwrap());
            let window = rt.create(0, kind::TEXT_WINDOW, b"text", b"").unwrap();
            let caller = rt.create(0, kind::ORDINARY, b"query", b"").unwrap();
            let values = |rt: &Runtime<_>| {
                rt.object(caller)
                    .unwrap()
                    .interpreter()
                    .unwrap()
                    .read(0, 44)
                    .unwrap()
                    .chunks_exact(4)
                    .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
                    .collect::<Vec<_>>()
            };
            let advance = |rt: &mut Runtime<_>, now| {
                rt.dispatch_command(0, command(caller, 162, 1)).unwrap();
                rt.update(now, 1).unwrap();
                rt.dispatch_command(0, command(caller, 163, 0)).unwrap();
            };
            rt.update(100, 1).unwrap();
            rt.dispatch_command(0, command(caller, 163, 0)).unwrap();
            let handle = values(&rt)[1];
            assert_ne!(handle, 0);
            assert_eq!(values(&rt)[2], handle);
            for index in [0, 4, 5, 6] {
                assert_eq!(values(&rt)[index], 0);
            }
            assert_eq!(
                rt.images().get(handle).unwrap().info().bit_depth,
                channels * 8
            );
            assert_eq!(
                rt.images().get(handle).unwrap().surface().pixel(1, 1),
                Some(text_color)
            );
            rt.images_mut()
                .get_mut(handle)
                .unwrap()
                .fill_rect_from_bottom(Rect::from_xywh(30, 5, 1, 1), 0xffabcdef);
            advance(&mut rt, 101);
            assert_eq!(values(&rt)[3], handle);
            assert_eq!(
                rt.images().get(handle).unwrap().surface().pixel(6, 1),
                Some(text_color)
            );
            assert_eq!(
                rt.drawing().target.as_ref().unwrap().pixel(30, 18),
                Some(marker)
            );
            let alias = rt.images_mut().share(handle).unwrap();
            advance(&mut rt, 102);
            assert_eq!(values(&rt)[7], handle);
            let empty = if channels == 3 { 0xff000000 } else { 0 };
            assert_eq!(
                rt.images().get(alias).unwrap().surface().pixel(1, 1),
                Some(empty)
            );
            assert_eq!(
                rt.images().get(alias).unwrap().surface().pixel(30, 18),
                Some(empty)
            );
            rt.images_mut()
                .get_mut(alias)
                .unwrap()
                .fill_rect_from_bottom(Rect::from_xywh(20, 15, 1, 1), 0xffccba91);
            rt.images_mut().recreate(handle, [41, 25]).unwrap();
            advance(&mut rt, 103);
            assert_eq!(values(&rt)[10], handle);
            assert_eq!(rt.images().get(handle).unwrap().info().size, [41, 25]);
            assert_eq!(
                rt.images().get(handle).unwrap().surface().pixel(1, 1),
                Some(0)
            );
            assert_eq!(
                rt.images().get(alias).unwrap().surface().pixel(1, 1),
                Some(text_color)
            );
            assert_eq!(
                rt.drawing().target.as_ref().unwrap().pixel(20, 8),
                Some(retained_marker)
            );
            advance(&mut rt, 104);
            let replacement = values(&rt)[8];
            assert_ne!(replacement, handle);
            assert!(rt.images().get(handle).is_err());
            assert_eq!(
                rt.images().get(alias).unwrap().surface().pixel(20, 8),
                Some(retained_marker)
            );
            assert_eq!(
                rt.images().get(replacement).unwrap().surface().pixel(20, 8),
                Some(empty)
            );
            advance(&mut rt, 105);
            assert_eq!(values(&rt)[9], 0);
            assert!(rt.images().get(replacement).is_ok());
            assert_eq!(
                rt.object(caller)
                    .unwrap()
                    .interpreter()
                    .unwrap()
                    .stack_bytes(),
                0xdeadbeefu32.to_le_bytes()
            );
            rt.update(106, 1).unwrap();
            assert!(rt.object(window).is_none());
            assert!(rt.images().get(replacement).is_err());
            assert_eq!(
                rt.images().get(alias).unwrap().surface().pixel(20, 8),
                Some(retained_marker)
            );
            rt.images_mut().release(alias).unwrap();
        }
    }
}
