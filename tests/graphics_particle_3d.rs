use katze_system2::{
    Result,
    expression::State,
    graphics::{Drawable, Drawables, GraphicsFactory, ParticleMesh, Projection},
    host::{
        graphics::{Surface, TextureFilter, TextureSource},
        resources::{ResourceMode, ResourceServices},
    },
    kcs::{ParticleHost, Program, ScriptRandom},
    runtime::{BaseObject, KcsFactory, ProgramLoader, Runtime, kind},
    task::{Command, CommandBuffers},
};
use std::{io::Write, sync::Arc};

fn ins(code: &mut Vec<u8>, opcode: u8, args: &[u32]) {
    code.push(opcode);
    for value in args {
        code.push(3);
        code.extend(value.to_le_bytes());
    }
}

fn native(code: &mut Vec<u8>, index: u32, args: &[u32]) {
    for &value in args {
        ins(code, 0x25, &[value]);
    }
    ins(code, 0x2b, &[index, args.len() as u32 * 4]);
}

fn encoded(code: &[u8], control: u32) -> Vec<u8> {
    let length = code.len() as u32;
    let mut bytes = b"KCS\0".to_vec();
    for value in [
        2,
        control,
        52,
        length,
        52 + length,
        0,
        0,
        256,
        64,
        52 + length,
        0,
        length,
    ] {
        bytes.extend(value.to_le_bytes());
    }
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
    encoder.write_all(code).unwrap();
    bytes.extend(encoder.finish().unwrap());
    bytes
}

struct Programs(Program);
impl ProgramLoader for Programs {
    fn load(&mut self, _: &[u8]) -> Result<Option<Program>> {
        Ok(Some(self.0.clone()))
    }
}

struct Files(Vec<u8>);
impl ResourceServices for Files {
    fn resolve(&mut self, category: &[u8], name: &[u8]) -> Result<Vec<u8>> {
        assert!(matches!(category, b"ptcl" | b"image"));
        Ok([category, b"/", name].concat())
    }
    fn read(&mut self, name: &[u8], mode: ResourceMode) -> Result<Option<Vec<u8>>> {
        if name.starts_with(b"file/") {
            assert_eq!(mode, ResourceMode::File);
            return match name {
                b"file/test" => Ok(Some(self.0.clone())),
                b"file/missing" => Ok(None),
                _ => panic!("unexpected synthetic file"),
            };
        }
        assert_eq!(mode, ResourceMode::LooseFirst);
        match name {
            b"ptcl/test" => Ok(Some(self.0.clone())),
            b"image/sprite" => Ok(None),
            b"ptcl/missing" => Ok(None),
            _ => panic!("unexpected synthetic resource"),
        }
    }
}

#[test]
fn native_particle_plugin_uses_the_file_category_and_clears_a_missing_load() -> Result<()> {
    use std::{cell::RefCell, rc::Rc};

    type Reads = Rc<RefCell<Vec<(Vec<u8>, ResourceMode)>>>;
    struct Resources {
        reads: Reads,
        program: Vec<u8>,
    }
    impl ResourceServices for Resources {
        fn resolve(&mut self, category: &[u8], name: &[u8]) -> Result<Vec<u8>> {
            assert!(matches!(category, b"ptcl" | b"image"));
            Ok([category, b"/", name].concat())
        }
        fn resolve_file(&mut self, category: &[u8], name: &[u8]) -> Result<Vec<u8>> {
            assert_eq!(category, b"ptclpi");
            assert_eq!(name, b"test");
            Ok(b"files/test.ppi".to_vec())
        }
        fn read(&mut self, name: &[u8], mode: ResourceMode) -> Result<Option<Vec<u8>>> {
            self.reads.borrow_mut().push((name.to_vec(), mode));
            Ok((name == b"ptcl/test").then(|| self.program.clone()))
        }
    }
    for budget in [1, 4096] {
        let mut code = Vec::new();
        for index in [271, 693] {
            native(&mut code, index, &[1, 0, 8, 1, 5000f32.to_bits(), 32]);
            ins(&mut code, 0x26, &[200 + u32::from(index == 693) * 4]);
        }
        code.push(0x3b);
        let mut data = vec![0; 256];
        data[..5].copy_from_slice(b"test\0");
        data[8..15].copy_from_slice(b"sprite\0");
        let mut runtime = Runtime::new(
            0,
            kind::ROOT,
            Box::new(BaseObject::new()),
            State::new(0),
            GraphicsFactory {
                fallback: KcsFactory::new(Programs(Program::from_code(&code, data, 128)?)),
            },
        );
        let reads: Reads = Default::default();
        runtime.set_resources(Resources {
            reads: reads.clone(),
            program: encoded(&[0x3b], 2),
        });
        runtime.set_budget(budget, 1 << 20);
        runtime.host_mut().surface_size = [8, 6];
        runtime.create(0, kind::PARTICLE_3D, b"", b"")?;
        let caller = runtime.create(0, kind::ORDINARY, b"", b"")?;
        runtime.update(1, 1)?;
        assert_eq!(
            *reads.borrow(),
            [
                (b"ptcl/test".to_vec(), ResourceMode::LooseFirst),
                (b"image/sprite".to_vec(), ResourceMode::LooseFirst),
                (b"files/test.ppi".to_vec(), ResourceMode::File),
            ]
        );
        let vm = runtime.object(caller).unwrap().interpreter().unwrap();
        assert_eq!(vm.read(200, 8)?, [1, 0, 0, 0, 1, 0, 0, 0]);
        assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
        assert!(
            runtime
                .drawables()
                .get(1)
                .unwrap()
                .particle_mesh()
                .is_none()
        );
    }
    Ok(())
}

#[test]
fn particle_runtime_loads_native_packets_resumes_and_shares_random_state() -> Result<()> {
    let mut particle_code = Vec::new();
    native(&mut particle_code, 33, &[]);
    ins(&mut particle_code, 0x26, &[0]);
    native(&mut particle_code, 35, &[16]);
    particle_code.push(0x3b);
    for (budget, control) in [1, 4096]
        .into_iter()
        .flat_map(|budget| [0, 1, 2].map(|control| (budget, control)))
    {
        let mut code = Vec::new();
        for (id, index, arguments) in [
            (1, 271, [1, 0, 8, 1, 5000f32.to_bits(), 32]),
            (2, 669, [2, 0, 176, 1, 32, 168]),
        ] {
            native(&mut code, index, &arguments);
            ins(&mut code, 0x26, &[200 + id * 4]);
            native(&mut code, 272, &[id]);
        }
        code.push(0x3b);
        let mut data = vec![0; 256];
        data[..5].copy_from_slice(b"test\0");
        data[8..15].copy_from_slice(b"sprite\0");
        data[168..176].copy_from_slice(b"context\0");
        data[176..183].copy_from_slice(b"unused\0");
        for i in 0..32 {
            data[32 + i * 4..36 + i * 4]
                .copy_from_slice(&(0xfed0_0000u32 + i as u32).to_le_bytes());
        }
        let mut runtime = Runtime::new(
            0,
            kind::ROOT,
            Box::new(BaseObject::new()),
            State::new(0),
            GraphicsFactory {
                fallback: KcsFactory::new(Programs(Program::from_code(&code, data, 128)?)),
            },
        );
        runtime.set_budget(budget, 1 << 20);
        runtime.host_mut().surface_size = [1279, 719];
        runtime.host_mut().random = ScriptRandom::seeded(17);
        runtime.set_resources(Files(encoded(&particle_code, control)));
        for _ in 0..2 {
            runtime.create(0, kind::PARTICLE_3D, b"", b"context")?;
        }
        let caller = runtime.create(0, kind::ORDINARY, b"start", b"")?;
        runtime.update(1, 1)?;
        for id in [1, 2] {
            assert_eq!(
                runtime
                    .object(caller)
                    .unwrap()
                    .interpreter()
                    .unwrap()
                    .read(200 + id * 4, 4)?,
                1u32.to_le_bytes()
            );
            let drawable = runtime.drawables().get(id).unwrap();
            assert_eq!(drawable.display(), u32::from(id == 1));
            assert_eq!(drawable.particle_mesh().is_some(), id == 1);
            assert_eq!(
                runtime.object(id).unwrap().creation_context(),
                Some(&b"context"[..])
            );
        }
        let mut expected = ScriptRandom::seeded(17);
        for time in [2, 5] {
            runtime.update(time, 1)?;
            for id in [1, 2] {
                let vm = runtime.object(id).unwrap().interpreter().unwrap();
                assert_eq!(vm.read(0, 4)?, expected.next_integer().to_le_bytes());
                assert_eq!(vm.read(16, 4)?, 0xfed0_0000u32.to_le_bytes());
                assert_eq!(vm.read(140, 4)?, 0xfed0_001fu32.to_le_bytes());
            }
        }
        let command = |code| Command {
            target: 1,
            sender: caller,
            code,
            data: [0; 3],
        };
        assert_eq!(runtime.dispatch_command(caller, command(324))?, 1);
        runtime.dispatch_command(caller, command(322))?;
        assert_eq!(runtime.dispatch_command(caller, command(324))?, 0);
        assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
        runtime.dispatch_command(caller, command(321))?;
        assert_eq!(runtime.drawables().get(1).unwrap().display(), 1);
        let detached = |code| Command {
            target: 2,
            ..command(code)
        };
        assert_eq!(runtime.dispatch_command(caller, detached(324))?, 1);
        runtime.dispatch_command(caller, detached(322))?;
        assert_eq!(runtime.dispatch_command(caller, detached(324))?, 0);
        runtime.dispatch_command(caller, detached(321))?;
        assert_eq!(runtime.dispatch_command(caller, detached(324))?, 1);
        assert_eq!(runtime.drawables().get(2).unwrap().display(), 0);
        runtime.dispatch_command(caller, detached(323))?;
        assert!(runtime.object(2).unwrap().interpreter().is_none());
        let mut plugin = [0; 0x290];
        plugin[0] = 1;
        plugin[4..14].copy_from_slice(b"file/test\0");
        assert!(
            runtime
                .dispatch_command_with_buffers(
                    caller,
                    command(320),
                    &mut CommandBuffers {
                        data1: Some(&mut plugin),
                        ..Default::default()
                    }
                )
                .is_err()
        );
        plugin[4..132].fill(0);
        plugin[4..17].copy_from_slice(b"file/missing\0");
        runtime.dispatch_command_with_buffers(
            caller,
            command(320),
            &mut CommandBuffers {
                data1: Some(&mut plugin),
                ..Default::default()
            },
        )?;
        assert_eq!(runtime.dispatch_command(caller, command(324))?, 0);
        runtime.dispatch_command(caller, command(323))?;
        assert!(runtime.object(1).unwrap().interpreter().is_none());
        assert!(
            runtime
                .drawables()
                .get(1)
                .unwrap()
                .particle_mesh()
                .is_none()
        );
        assert_eq!(
            runtime.host_mut().random.next_integer(),
            expected.next_integer()
        );
    }
    Ok(())
}

#[test]
fn particle_mesh_projects_offsets_and_preserves_texture_lifetime_and_quad_flags() -> Result<()> {
    let mut host = ParticleHost {
        surface_size: [1279, 719],
        depth_offset: 5000.,
        ..Default::default()
    };
    host.reset_quads(2, [8., 4.])?;
    host.quad_flags[1] = 0;
    for vertex in &mut host.quads[0] {
        vertex.position[0] += 100.;
        vertex.position[1] += 80.;
    }
    host.offsets[0] = [2., 3., 0., 0.];
    let texture = Arc::new(Surface::from_bgra([1, 1], vec![3, 2, 1, 255])?);
    let mut mesh = ParticleMesh::new(&host, Some(texture.clone()), 59000.)?;
    mesh.set_opacity(128);
    let quad = mesh.projected_quad(0, &Projection::default()).unwrap();
    assert_eq!(quad[0].position[..2], [98., 77.]);
    assert_eq!(quad[0].rhw, 0.001);
    assert_eq!(quad[0].color, 0x7fff_ffff);
    let mut drawings = Drawables::default();
    drawings.insert(1, Drawable::from_particle_mesh(mesh))?;
    drawings.set_display(1, 1);
    drop(texture);
    let frame = drawings.compose(
        &Projection::default(),
        std::array::from_fn(|i| if i % 5 == 0 { 1. } else { 0. }),
        TextureFilter::Point,
        None,
    )?;
    assert_eq!(frame.commands.len(), 2);
    let TextureSource::Image(image) = &frame.commands[0].texture.as_ref().unwrap().source else {
        panic!("expected image source")
    };
    assert_eq!(image.pixels(), [3, 2, 1, 255]);
    assert_eq!(frame.commands[0].vertices[0].position, quad[0].position);
    assert_eq!(frame.commands[1].vertices[0].position, quad[2].position);
    drawings.remove(1);
    assert_eq!(image.pixels(), [3, 2, 1, 255]);
    Ok(())
}

#[test]
fn particle_scripts_query_source_color_position_and_base_with_missing_source_retention()
-> Result<()> {
    let mut particle_code = Vec::new();
    native(&mut particle_code, 47, &[]);
    ins(&mut particle_code, 0x26, &[0]);
    native(&mut particle_code, 48, &[4, 8]);
    native(&mut particle_code, 49, &[12, 16, 20]);
    particle_code.push(0x3b);
    let mut code = Vec::new();
    native(&mut code, 271, &[1, 0, 8, 1, 5000f32.to_bits(), 32]);
    native(&mut code, 272, &[1]);
    code.push(0x3b);
    let mut data = vec![0; 256];
    data[..5].copy_from_slice(b"test\0");
    data[8..15].copy_from_slice(b"sprite\0");
    let mut runtime = Runtime::new(
        0,
        kind::ROOT,
        Box::new(BaseObject::new()),
        State::new(0),
        GraphicsFactory {
            fallback: KcsFactory::new(Programs(Program::from_code(&code, data, 128)?)),
        },
    );
    runtime.set_resources(Files(encoded(&particle_code, 2)));
    runtime.create(0, kind::PARTICLE_3D, b"", b"")?;
    let caller = runtime.create(0, kind::ORDINARY, b"", b"")?;
    runtime.update(1, 1)?;
    runtime.drawables_mut().insert(100, Drawable::default())?;
    runtime.drawables_mut().set_color(100, 0x1234_5678, 0);
    runtime.drawables_mut().set_position(100, [101., -27., 17.]);
    runtime.drawables_mut().set_base_point(100, [3., 7., 5000.]);
    let mut source = Command {
        target: 1,
        sender: caller,
        code: 327,
        data: [0, 100, 0],
    };
    runtime.dispatch_command(caller, source)?;
    let expected: Vec<u8> = [
        0x1234_5678,
        101f32.to_bits(),
        (-27f32).to_bits(),
        3f32.to_bits(),
        7f32.to_bits(),
        5000f32.to_bits(),
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    for frame in [2, 3] {
        runtime.update(frame, 1)?;
        assert_eq!(
            runtime
                .object(1)
                .unwrap()
                .interpreter()
                .unwrap()
                .read(0, 24)?,
            expected
        );
        runtime.drawables_mut().remove(100);
    }
    source.data[1] = 0;
    runtime.dispatch_command(caller, source)?;
    runtime.update(4, 1)?;
    assert_eq!(
        runtime
            .object(1)
            .unwrap()
            .interpreter()
            .unwrap()
            .read(0, 24)?,
        [0; 24]
    );
    Ok(())
}

#[test]
fn external_particle_controls_mesh_and_wait_through_the_runtime() -> Result<()> {
    use katze_system2::host::effect::{
        EffectServices, ParticleContext, ParticleFrame, ParticlePlayer,
    };
    use std::{cell::RefCell, rc::Rc};

    #[derive(Debug, PartialEq)]
    enum Event {
        Open,
        Start,
        Stop,
        Advance(u32, u32),
        Drop,
    }

    struct HostEffect(Rc<RefCell<Vec<Event>>>);
    struct Player(Rc<RefCell<Vec<Event>>>);

    impl EffectServices for HostEffect {
        fn open_particle(
            &mut self,
            task_id: u32,
            name: &[u8],
            bytes: &[u8],
        ) -> Result<Option<Box<dyn ParticlePlayer>>> {
            assert_eq!(task_id, 1);
            assert_eq!(name, b"file/test");
            assert_eq!(bytes, b"synthetic particle plugin");
            self.0.borrow_mut().push(Event::Open);
            Ok(Some(Box::new(Player(self.0.clone()))))
        }
    }
    impl ParticlePlayer for Player {
        fn start(&mut self, context: ParticleContext<'_>, frame: ParticleFrame<'_>) -> Result<()> {
            assert_eq!(context.surface_size, [320, 180]);
            assert_eq!(context.texture_size, [256.; 2]);
            assert_eq!(context.source.unwrap().position_2d, [12., 34.]);
            assert_eq!(frame.quads[0][0].color, u32::MAX);
            frame.quads[0][0].color = 0xff00_ffff;
            context.random.next_integer();
            self.0.borrow_mut().push(Event::Start);
            *frame.active = context.parameters[0] == 123;
            Ok(())
        }
        fn advance(
            &mut self,
            context: ParticleContext<'_>,
            frame: ParticleFrame<'_>,
        ) -> Result<()> {
            context.random.next_float();
            self.0
                .borrow_mut()
                .push(Event::Advance(context.elapsed, context.delta));
            if context.elapsed == 4 {
                *frame.active = false;
            }
            Ok(())
        }
        fn stop(&mut self) {
            self.0.borrow_mut().push(Event::Stop);
        }
    }
    impl Drop for Player {
        fn drop(&mut self) {
            self.0.borrow_mut().push(Event::Drop);
        }
    }

    let events = Rc::new(RefCell::new(Vec::new()));
    let mut random = katze_system2::kcs::ScriptRandom::seeded(91);
    let mut runtime = Runtime::new(
        0,
        kind::ROOT,
        Box::new(BaseObject::new()),
        State::new(0),
        GraphicsFactory {
            fallback: KcsFactory::new(Programs(Program::from_code(&[0x3b], Vec::new(), 128)?)),
        },
    );
    runtime.host_mut().surface_size = [320, 180];
    runtime.host_mut().random = random.clone();
    runtime.set_resources(Files(b"synthetic particle plugin".to_vec()));
    runtime.set_effect_services(HostEffect(events.clone()));
    let id = runtime.create(0, kind::PARTICLE_3D, b"", b"")?;
    runtime.drawables_mut().insert(100, Drawable::default())?;
    runtime.drawables_mut().set_position(100, [12., 34., 0.]);
    let command = |code| Command {
        target: id,
        sender: 0,
        code,
        data: [0; 3],
    };
    let mut plugin = [0; 0x190];
    plugin[0] = 1;
    plugin[4..14].copy_from_slice(b"file/test\0");
    plugin[0x104] = 1;
    plugin[0x10c] = 123;
    runtime.dispatch_command_with_buffers(
        0,
        command(320),
        &mut CommandBuffers {
            data1: Some(&mut plugin),
            ..Default::default()
        },
    )?;
    runtime.dispatch_command(
        0,
        Command {
            data: [0, 100, 0],
            ..command(327)
        },
    )?;
    runtime.dispatch_command(0, command(321))?;
    let drawable = runtime.drawables().get(id).unwrap();
    assert_eq!(drawable.display(), 1);
    assert_eq!(
        drawable
            .particle_mesh()
            .unwrap()
            .projected_quad(0, &Projection::default())
            .unwrap()[0]
            .color,
        0xff00_ffff
    );
    assert_eq!(runtime.dispatch_command(0, command(324))?, 1);
    for tick in [10, 14, 20] {
        runtime.update(tick, 1)?;
    }
    assert_eq!(runtime.dispatch_command(0, command(324))?, 0);
    assert_eq!(runtime.drawables().get(id).unwrap().display(), 0);
    runtime.dispatch_command(0, command(321))?;
    runtime.dispatch_command(0, command(322))?;
    runtime.dispatch_command(0, command(322))?;
    runtime.update(30, 1)?;
    runtime.dispatch_command_with_buffers(
        0,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut [0; 128]),
            ..Default::default()
        },
    )?;
    runtime.dispatch_command(0, command(321))?;
    assert_eq!(runtime.dispatch_command(0, command(324))?, 0);
    assert_eq!(runtime.drawables().get(id).unwrap().display(), 0);
    runtime.update(32, 1)?;
    runtime.dispatch_command(0, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(id)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    assert_eq!(
        *events.borrow(),
        [
            Event::Open,
            Event::Start,
            Event::Advance(0, 1),
            Event::Advance(4, 4),
            Event::Start,
            Event::Stop,
            Event::Start,
            Event::Drop
        ]
    );
    for _ in 0..3 {
        random.next_integer();
    }
    for _ in 0..2 {
        random.next_float();
    }
    assert_eq!(
        runtime.host_mut().random.next_integer(),
        random.next_integer()
    );
    assert_eq!(runtime.host_mut().random.next_float(), random.next_float());
    Ok(())
}
