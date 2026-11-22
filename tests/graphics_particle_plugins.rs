use katze_system2::{
    Result,
    expression::State,
    graphics::{GraphicsFactory, Projection},
    host::resources::{ResourceMode, ResourceServices},
    kcs::{Program, ScriptRandom},
    runtime::{BaseObject, KcsFactory, ProgramLoader, Runtime, kind},
    task::{Command, CommandBuffers},
};

fn plugin(name: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; 512];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[64..68].copy_from_slice(b"PE\0\0");
    for (at, value) in [(68, 0x14cu16), (70, 1), (84, 112), (88, 0x10b)] {
        bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }
    for (at, value) in [
        (60, 64u32),
        (180, 1),
        (184, 0x1000),
        (212, 0x1000),
        (216, 256),
        (220, 256),
        (268, 0x1040),
        (272, 1),
        (276, 4),
        (284, 0x1054),
        (348, 0x1068),
        (352, 0x1070),
    ] {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes[320..320 + name.len()].copy_from_slice(name);
    bytes[360..366].copy_from_slice(&[0xb8, 1, 0, 2, 0, 0xc3]);
    if name == b"rising3.ppi" {
        bytes[361] = 0;
    }
    if matches!(
        name,
        b"em_down.ppi"
            | b"em_silent.ppi"
            | b"em_kyupin.ppi"
            | b"energy.ppi"
            | b"digi.ppi"
            | b"digiring.ppi"
            | b"em_shy.ppi"
            | b"thunder.ppi"
            | b"protect.ppi"
            | b"mirror.ppi"
            | b"aoi.ppi"
            | b"radiate.ppi"
            | b"dark_tri.ppi"
            | b"cmnptcl.ppi"
    ) {
        bytes[361] = 2;
    }
    bytes[368..374].copy_from_slice(&[0xb8, 1, 0, 0, 0, 0xc3]);
    if name == b"spark.ppi" {
        bytes[340..344].copy_from_slice(&0x1090u32.to_le_bytes());
        bytes[400..403].copy_from_slice(&[0x55, 0x8b, 0xec]);
        bytes[435] = 0x68;
        bytes[436..440].copy_from_slice(&0x324u32.to_le_bytes());
    }
    if name == b"concent.ppi" {
        bytes[340..344].copy_from_slice(&0x1090u32.to_le_bytes());
        bytes[400..406].copy_from_slice(&[0x55, 0x8b, 0xec, 0x6a, 0x60, 0xe8]);
    }
    if name == b"aoi.ppi" {
        bytes[340..344].copy_from_slice(&0x1090u32.to_le_bytes());
        bytes[400..404].copy_from_slice(&[0x55, 0x8b, 0xec, 0x68]);
        bytes[404..408].copy_from_slice(&0xacu32.to_le_bytes());
    }
    bytes
}

struct Files(Vec<u8>);
impl ResourceServices for Files {
    fn resolve(&mut self, category: &[u8], name: &[u8]) -> Result<Vec<u8>> {
        assert_eq!(category, b"image");
        assert!(name.is_empty());
        Ok(Vec::new())
    }

    fn resolve_file(&mut self, category: &[u8], name: &[u8]) -> Result<Vec<u8>> {
        assert_eq!(category, b"ptclpi");
        Ok(name.to_vec())
    }
    fn read(&mut self, _: &[u8], mode: ResourceMode) -> Result<Option<Vec<u8>>> {
        assert_eq!(mode, ResourceMode::File);
        Ok(Some(self.0.clone()))
    }
}

struct Programs(Program);
impl ProgramLoader for Programs {
    fn load(&mut self, _: &[u8]) -> Result<Option<Program>> {
        Ok(Some(self.0.clone()))
    }
}

fn runtime(bytes: Vec<u8>) -> Result<Runtime<GraphicsFactory<KcsFactory<Programs>>>> {
    runtime_with_count(bytes, 8)
}

fn runtime_with_count(
    bytes: Vec<u8>,
    count: u32,
) -> Result<Runtime<GraphicsFactory<KcsFactory<Programs>>>> {
    let mut code = Vec::new();
    for value in [1u32, 0, 16, count, 5000f32.to_bits(), 32] {
        code.extend([0x25, 3]);
        code.extend(value.to_le_bytes());
    }
    code.extend([0x2b, 3]);
    code.extend(693u32.to_le_bytes());
    code.push(3);
    code.extend(24u32.to_le_bytes());
    code.push(0x3b);
    let mut data = vec![0; 256];
    data[..10].copy_from_slice(b"effect.ppi");
    for (i, value) in [20f32, 0., 5., 10., 60., 8., 1.].into_iter().enumerate() {
        data[32 + i * 4..36 + i * 4].copy_from_slice(&value.to_le_bytes());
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
    runtime.host_mut().surface_size = [1280, 720];
    runtime.host_mut().random = ScriptRandom::seeded(17);
    runtime.set_resources(Files(bytes));
    runtime.create(0, kind::PARTICLE_3D, b"", b"")?;
    runtime.create(0, kind::ORDINARY, b"", b"")?;
    Ok(runtime)
}

fn command(code: u32) -> Command {
    Command {
        target: 1,
        sender: 2,
        code,
        data: [0; 3],
    }
}

fn assert_random(
    runtime: &mut Runtime<GraphicsFactory<KcsFactory<Programs>>>,
    expected: &ScriptRandom,
) {
    let mut actual = runtime.host_mut().random.clone();
    let mut expected = expected.clone();
    assert_eq!(actual.next_integer(), expected.next_integer());
    assert_eq!(actual.next_float(), expected.next_float());
}

#[test]
fn emitter_reads_current_config_on_each_start_and_uses_shared_random_and_mesh() -> Result<()> {
    use std::{cell::RefCell, rc::Rc};

    struct ConfigFiles {
        bytes: Rc<RefCell<Vec<u8>>>,
        reads: Rc<RefCell<Vec<Vec<u8>>>>,
    }
    impl ResourceServices for ConfigFiles {
        fn resolve(&mut self, category: &[u8], name: &[u8]) -> Result<Vec<u8>> {
            if category == b"image" {
                assert!(name.is_empty());
                return Ok(Vec::new());
            }
            assert_eq!(category, b"ptcldat");
            Ok([b"custom-data/".as_slice(), name].concat())
        }
        fn resolve_file(&mut self, _: &[u8], name: &[u8]) -> Result<Vec<u8>> {
            Ok(name.to_vec())
        }
        fn read(&mut self, name: &[u8], mode: ResourceMode) -> Result<Option<Vec<u8>>> {
            if mode == ResourceMode::File {
                return Ok(Some(plugin(b"cmnptcl.ppi")));
            }
            assert_eq!(mode, ResourceMode::LooseFirst);
            self.reads.borrow_mut().push(name.to_vec());
            Ok(Some(self.bytes.borrow().clone()))
        }
    }
    let bytes = Rc::new(RefCell::new(
        b"<plist><dict>\
        <key>duration</key><real>-1</real>\
        <key>particleLifespan</key><real>0.1</real>\
        <key>startParticleSize</key><real>30</real>\
        <key>finishParticleSize</key><real>30</real>\
        <key>startColorAlpha</key><real>1</real>\
        <key>finishColorAlpha</key><real>1</real>\
        </dict></plist>"
            .to_vec(),
    ));
    let reads = Rc::new(RefCell::new(Vec::new()));
    let mut runtime = runtime_with_count(plugin(b"cmnptcl.ppi"), 2)?;
    runtime.set_resources(ConfigFiles {
        bytes: bytes.clone(),
        reads: reads.clone(),
    });
    runtime.update(1, 1)?;
    assert!(reads.borrow().is_empty());
    runtime.dispatch_command(2, command(321))?;
    assert_eq!(&*reads.borrow(), &[b"custom-data/ptcl20000.plist".to_vec()]);
    let mut expected = ScriptRandom::seeded(17);
    for _ in 0..38 {
        expected.next_float();
    }
    runtime.update(2, 1)?;
    runtime.update(6, 1)?;
    assert_random(&mut runtime, &expected);
    let quad = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .projected_quad(0, &Projection::default())
        .unwrap();
    assert_eq!(quad[0].color >> 24, 255);
    assert!(quad[1].position[0] > quad[0].position[0]);
    runtime.dispatch_command(2, command(322))?;
    *bytes.borrow_mut() = b"<plist><dict><key>speed</key><real>120</real></dict></plist>".to_vec();
    let mut parameters = [0u8; 128];
    for (i, v) in [3f32, 9., 1.].into_iter().enumerate() {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    runtime.dispatch_command(2, command(321))?;
    assert_eq!(reads.borrow()[1], b"custom-data/ptcl3009.plist");
    for _ in 0..38 {
        expected.next_float();
    }
    runtime.update(7, 1)?;
    runtime.update(11, 1)?;
    assert_random(&mut runtime, &expected);
    let moved = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .projected_quad(0, &Projection::default())
        .unwrap();
    assert!(moved[0].position[0] > quad[0].position[0]);
    assert_eq!(moved[0].color >> 24, 255);
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    Ok(())
}

#[test]
fn rain_shares_random_state_projects_motion_and_restarts_with_current_parameters() -> Result<()> {
    let mut runtime = runtime(plugin(b"rain.ppi"))?;
    let mut expected = ScriptRandom::seeded(17);
    runtime.update(1, 1)?;
    assert_eq!(runtime.dispatch_command(2, command(324))?, 0);
    assert!(runtime.object(1).unwrap().interpreter().is_none());
    assert_random(&mut runtime, &expected);
    for i in 0..8 {
        expected.next_integer();
        expected.next_integer();
        for _ in 0..4 + usize::from(i < 4) {
            expected.next_float();
        }
    }
    runtime.dispatch_command(2, command(321))?;
    assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
    assert_random(&mut runtime, &expected);
    let view = Projection::default();
    runtime.update(2, 1)?;
    expected.next_integer();
    let first = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .projected_quad(0, &view)
        .unwrap();
    assert_eq!(first[0].color >> 24, 0);
    assert_ne!(first[0].position[1], first[1].position[1]);
    assert!(
        first
            .iter()
            .all(|v| v.rhw > 0. && v.uv.iter().all(|&n| (0.0..=1.0).contains(&n)))
    );
    runtime.update(3, 1)?;
    expected.next_integer();
    assert_random(&mut runtime, &expected);
    let mesh = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .clone();
    let second = mesh.projected_quad(0, &view).unwrap();
    assert!(second[0].position[1] > first[0].position[1]);
    assert!(second[0].color >> 24 >= 50);
    runtime.dispatch_command(2, command(322))?;
    runtime.update(4, 1)?;
    assert_random(&mut runtime, &expected);
    assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
    assert_eq!(
        runtime.drawables().get(1).unwrap().particle_mesh(),
        Some(&mesh)
    );
    let mut parameters = [0; 128];
    for (i, value) in [80f32, 0., 0., 0., 60., 8., 0.].into_iter().enumerate() {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    runtime.dispatch_command(2, command(321))?;
    for _ in 0..16 {
        expected.next_integer();
    }
    for _ in 0..32 {
        expected.next_float();
    }
    runtime.update(5, 1)?;
    expected.next_integer();
    let restarted = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .projected_quad(0, &view)
        .unwrap();
    assert_eq!(restarted[0].color >> 24, 0);
    assert_eq!(restarted[0].position[1], restarted[1].position[1]);
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    assert_eq!(runtime.dispatch_command(2, command(324))?, 0);
    runtime.update(6, 1)?;
    assert_random(&mut runtime, &expected);
    Ok(())
}

#[test]
fn invalid_plugin_metadata_and_layout_are_rejected_before_start() -> Result<()> {
    let bytes = plugin(b"rain.ppi");
    for length in [0, 1, 63, 87, 199, 239, 295, 328, 351, 365, 373] {
        let mut runtime = runtime(bytes[..length].to_vec())?;
        assert!(runtime.update(1, 1).is_err());
        assert!(
            runtime
                .drawables()
                .get(1)
                .unwrap()
                .particle_mesh()
                .is_none()
        );
    }
    for at in [68, 88, 268, 272, 276, 284, 320, 361, 369] {
        let mut bytes = plugin(b"rain.ppi");
        bytes[at] = 0;
        assert!(runtime(bytes)?.update(1, 1).is_err());
    }
    for (name, version) in [
        (b"rain.ppi".as_slice(), 2),
        (b"em_down.ppi", 1),
        (b"em_silent.ppi", 1),
        (b"swordspark.ppi", 2),
        (b"cmnptcl.ppi", 1),
        (b"rubble.ppi", 2),
    ] {
        let mut bytes = plugin(name);
        bytes[361] = version;
        assert!(runtime(bytes)?.update(1, 1).is_err());
    }
    let mut bytes = plugin(b"aoi.ppi");
    bytes[404..408].copy_from_slice(&0xbcu32.to_le_bytes());
    assert!(runtime(bytes)?.update(1, 1).is_err());
    let mut bytes = plugin(b"concent.ppi");
    bytes[404] = 0x48;
    assert!(runtime(bytes)?.update(1, 1).is_err());
    for count in [0, 5] {
        let mut runtime = runtime_with_count(plugin(b"em_silent.ppi"), count)?;
        assert!(runtime.update(1, 1).is_err());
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
fn legacy_concentration_uses_its_six_parameters_and_starts_hidden() -> Result<()> {
    let mut bytes = plugin(b"concent.ppi");
    bytes[400..406].copy_from_slice(&[0x6a, 0x40, 0xe8, 0, 0, 0]);
    let mut runtime = runtime_with_count(bytes, 8)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (i, value) in [4f32, 20., 640., 360., 1280., 720.].into_iter().enumerate() {
        parameters[4 * i..4 * i + 4].copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    runtime.dispatch_command(2, command(321))?;
    let view = Projection::default();
    let trail = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .projected_quad(2, &view)
        .unwrap();
    assert_eq!(trail[0].color >> 24, 0);
    runtime.update(2, 1)?;
    let trail = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .projected_quad(2, &view)
        .unwrap();
    assert_eq!(trail[0].color >> 24, 255);
    assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
    Ok(())
}

#[test]
fn notice_follows_source_positions_retains_missing_sources_and_keeps_random_state() -> Result<()> {
    use katze_system2::graphics::Drawable;

    let mut runtime = runtime(plugin(b"em_notice.ppi"))?;
    runtime.update(1, 1)?;
    let expected = ScriptRandom::seeded(17);
    let mut parameters = [0; 128];
    for (i, value) in [810f32, 181., 1., 50., 1., 1., 1., 1., 1.]
        .into_iter()
        .enumerate()
    {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    runtime.drawables_mut().insert(100, Drawable::default())?;
    runtime.drawables_mut().set_position(100, [640., 360., 0.]);
    let mut source = command(327);
    source.data[1] = 100;
    runtime.dispatch_command(2, source)?;
    runtime.dispatch_command(2, command(321))?;
    let view = Projection::default();
    runtime.update(2, 1)?;
    let quad = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .projected_quad(0, &view)
        .unwrap();
    assert_eq!(quad[0].position[..2], [874., 117.]);
    assert_eq!(quad[1].position[..2], [746., 117.]);
    assert_eq!(quad[0].color, u32::MAX);
    runtime.drawables_mut().set_position(100, [656., 352., 99.]);
    runtime.update(3, 1)?;
    let moved = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .projected_quad(0, &view)
        .unwrap();
    assert_eq!(moved[0].position[..2], [890., 109.]);
    runtime.drawables_mut().remove(100);
    runtime.update(4, 1)?;
    assert_eq!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .unwrap()
            .projected_quad(0, &view)
            .unwrap(),
        moved
    );
    source.data[1] = 0;
    runtime.dispatch_command(2, source)?;
    runtime.update(5, 1)?;
    let unbound = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .projected_quad(0, &view)
        .unwrap();
    assert_eq!(unbound[0].position[..2], [234., -243.]);
    assert_eq!(unbound[0].color >> 24, 0);
    assert_random(&mut runtime, &expected);
    runtime.dispatch_command(2, command(322))?;
    runtime.update(6, 1)?;
    assert_eq!(runtime.dispatch_command(2, command(324))?, 0);
    assert_random(&mut runtime, &expected);
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    Ok(())
}

#[test]
fn anger_shares_random_initialization_updates_fades_and_restarts() -> Result<()> {
    use katze_system2::graphics::Drawable;

    let mut runtime = runtime(plugin(b"em_oko.ppi"))?;
    runtime.update(1, 1)?;
    let mut expected = ScriptRandom::seeded(17);
    let mut parameters = [0; 128];
    for (i, value) in [901f32, 176., 86., 10., 15., 25.].into_iter().enumerate() {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    runtime.drawables_mut().insert(100, Drawable::default())?;
    runtime.drawables_mut().set_position(100, [640., 360., 0.]);
    let mut source = command(327);
    source.data[1] = 100;
    runtime.dispatch_command(2, source)?;
    runtime.dispatch_command(2, command(321))?;
    for _ in 0..64 {
        expected.next_float();
    }
    assert_random(&mut runtime, &expected);
    let view = Projection::default();
    runtime.update(2, 1)?;
    expected.next_integer();
    let first = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .projected_quad(0, &view)
        .unwrap();
    assert_eq!(first[0].color >> 24, 0);
    for frame in 3..=5 {
        runtime.update(frame, 1)?;
        expected.next_integer();
        assert_random(&mut runtime, &expected);
    }
    let mesh = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .clone();
    let moved = mesh.projected_quad(0, &view).unwrap();
    assert_ne!(first[0].position, moved[0].position);
    assert!(moved[0].color >> 24 > 0);
    assert_ne!(moved[0].position[1], moved[1].position[1]);
    runtime.dispatch_command(2, command(322))?;
    runtime.update(6, 1)?;
    assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
    assert_eq!(
        runtime.drawables().get(1).unwrap().particle_mesh(),
        Some(&mesh)
    );
    assert_random(&mut runtime, &expected);
    runtime.dispatch_command(2, command(321))?;
    for _ in 0..64 {
        expected.next_float();
    }
    runtime.update(7, 1)?;
    expected.next_integer();
    let restarted = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .projected_quad(0, &view)
        .unwrap();
    assert_eq!(restarted[0].color >> 24, 0);
    assert_ne!(restarted[0].position, first[0].position);
    assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
    runtime.dispatch_command(2, command(323))?;
    runtime.update(8, 1)?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    assert_random(&mut runtime, &expected);
    Ok(())
}

#[test]
fn sigh_uses_mirrored_atlas_regions_drains_trails_and_restarts_without_random_draws() -> Result<()>
{
    use katze_system2::graphics::Drawable;

    let mut runtime = runtime(plugin(b"em_sigh.ppi"))?;
    let expected = ScriptRandom::seeded(17);
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (i, value) in [810f32, 181., 1., 60., 5., 5.].into_iter().enumerate() {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    runtime.drawables_mut().insert(100, Drawable::default())?;
    runtime.drawables_mut().set_position(100, [640., 360., 0.]);
    let mut source = command(327);
    source.data[1] = 100;
    runtime.dispatch_command(2, source)?;
    runtime.dispatch_command(2, command(321))?;
    runtime.update(2, 1)?;
    let view = Projection::default();
    let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
    let head = mesh.projected_quad(0, &view).unwrap();
    let trail = mesh.projected_quad(1, &view).unwrap();
    assert_eq!(head[0].uv, [0.5, 0.]);
    assert_eq!(head[3].uv, [0., 0.5]);
    assert_eq!(trail[0].uv, [1., 0.]);
    assert_eq!(trail[3].uv, [0.5, 0.5]);
    assert_eq!(head[0].color >> 24, 0);
    assert_eq!(trail[0].color >> 24, 30);
    assert_ne!(head[0].rhw, trail[0].rhw);
    for frame in 3..=42 {
        runtime.update(frame, 1)?;
    }
    let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
    let head = mesh.projected_quad(0, &view).unwrap();
    assert_eq!(head[0].color >> 24, 255);
    for index in 1..8 {
        assert_eq!(mesh.projected_quad(index, &view).unwrap()[0].color >> 24, 0);
    }
    runtime.drawables_mut().set_position(100, [650., 380., 0.]);
    runtime.update(43, 1)?;
    let mesh = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .clone();
    assert_ne!(
        mesh.projected_quad(0, &view).unwrap()[0].position,
        head[0].position
    );
    runtime.dispatch_command(2, command(322))?;
    runtime.update(44, 1)?;
    assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
    assert_eq!(
        runtime.drawables().get(1).unwrap().particle_mesh(),
        Some(&mesh)
    );
    runtime.dispatch_command(2, command(321))?;
    runtime.update(45, 1)?;
    let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
    assert_eq!(mesh.projected_quad(0, &view).unwrap()[0].color >> 24, 0);
    assert_eq!(mesh.projected_quad(1, &view).unwrap()[0].color >> 24, 30);
    assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
    runtime.dispatch_command(2, command(323))?;
    runtime.update(46, 1)?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    assert_random(&mut runtime, &expected);
    Ok(())
}

#[test]
fn down_uses_shared_random_atlas_regions_source_following_and_restart() -> Result<()> {
    use katze_system2::graphics::Drawable;

    let mut runtime = runtime(plugin(b"em_down.ppi"))?;
    runtime.update(1, 1)?;
    let mut expected = ScriptRandom::seeded(17);
    let mut parameters = [0; 128];
    for (i, value) in [1125f32, 19., 27., -60., 80., 13., 5., 80., 5., 5.]
        .into_iter()
        .enumerate()
    {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    runtime.drawables_mut().insert(100, Drawable::default())?;
    runtime.drawables_mut().set_position(100, [640., 360., 0.]);
    let mut source = command(327);
    source.data[1] = 100;
    runtime.dispatch_command(2, source)?;
    runtime.dispatch_command(2, command(321))?;
    for _ in 0..14 {
        expected.next_float();
    }
    assert_random(&mut runtime, &expected);
    let view = Projection::default();
    runtime.update(2, 1)?;
    let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
    let head = mesh.projected_quad(0, &view).unwrap();
    let line = mesh.projected_quad(1, &view).unwrap();
    assert_eq!([head[0].uv, head[3].uv], [[0.25, 0.], [1., 0.5]]);
    assert_eq!([line[0].uv, line[3].uv], [[0., 0.], [0.25, 1.]]);
    assert_eq!(head[0].color >> 24, 0);
    for frame in 3..=70 {
        runtime.update(frame, 1)?;
    }
    let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
    let head = mesh.projected_quad(0, &view).unwrap();
    assert!(head[0].color >> 24 > 0);
    assert_eq!(mesh.projected_quad(7, &view).unwrap()[0].color >> 24, 255);
    runtime.drawables_mut().set_position(100, [650., 380., 0.]);
    runtime.update(71, 1)?;
    let mesh = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .clone();
    let moved = mesh.projected_quad(0, &view).unwrap();
    assert_eq!(moved[0].position[0] - head[0].position[0], 10.);
    assert_eq!(moved[0].position[1] - head[0].position[1], 20.);
    runtime.dispatch_command(2, command(322))?;
    runtime.update(72, 1)?;
    assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
    assert_eq!(
        runtime.drawables().get(1).unwrap().particle_mesh(),
        Some(&mesh)
    );
    runtime.dispatch_command(2, command(321))?;
    for _ in 0..14 {
        expected.next_float();
    }
    runtime.update(73, 1)?;
    let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
    assert_eq!(mesh.projected_quad(0, &view).unwrap()[0].color >> 24, 0);
    assert_eq!(mesh.projected_quad(1, &view).unwrap()[0].color >> 24, 0);
    assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
    assert_random(&mut runtime, &expected);
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    Ok(())
}

#[test]
fn sweat_preserves_random_state_drains_trails_and_restarts_from_the_current_source() -> Result<()> {
    use katze_system2::graphics::Drawable;

    let mut runtime = runtime(plugin(b"em_sweat.ppi"))?;
    runtime.update(1, 1)?;
    let expected = ScriptRandom::seeded(17);
    let mut parameters = [0; 128];
    for (i, value) in [821f32, 166., 86., 20., 30.].into_iter().enumerate() {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    runtime.drawables_mut().insert(100, Drawable::default())?;
    runtime.drawables_mut().set_position(100, [640., 360., 0.]);
    let mut source = command(327);
    source.data[1] = 100;
    runtime.dispatch_command(2, source)?;
    runtime.dispatch_command(2, command(321))?;
    runtime.update(2, 1)?;
    let view = Projection::default();
    let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
    let first = mesh.projected_quad(0, &view).unwrap();
    assert_eq!(first[0].color >> 24, 0);
    assert_eq!(mesh.projected_quad(1, &view).unwrap()[0].color >> 24, 30);
    assert_eq!([first[0].uv, first[3].uv], [[0., 0.], [1., 1.]]);
    for frame in 3..=100 {
        runtime.update(frame, 1)?;
    }
    let mesh = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .clone();
    let head = mesh.projected_quad(0, &view).unwrap();
    assert_eq!(head[0].color >> 24, 255);
    assert_ne!(head[0].position[1], first[0].position[1]);
    for i in 1..8 {
        assert_eq!(mesh.projected_quad(i, &view).unwrap()[0].color >> 24, 0);
    }
    runtime.dispatch_command(2, command(322))?;
    runtime.update(101, 1)?;
    assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
    assert_eq!(
        runtime.drawables().get(1).unwrap().particle_mesh(),
        Some(&mesh)
    );
    runtime.drawables_mut().set_position(100, [650., 380., 0.]);
    runtime.dispatch_command(2, command(321))?;
    runtime.update(102, 1)?;
    let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
    let restarted = mesh.projected_quad(0, &view).unwrap();
    assert_eq!(restarted[0].color >> 24, 0);
    assert_eq!(restarted[0].position[0] - first[0].position[0], 10.);
    assert_eq!(restarted[0].position[1] - first[0].position[1], 20.);
    assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
    assert_random(&mut runtime, &expected);
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    Ok(())
}

#[test]
fn dis_shares_jitter_randomness_and_restores_mirrored_geometry_on_restart() -> Result<()> {
    use katze_system2::graphics::Drawable;

    let mut runtime = runtime(plugin(b"em_dis.ppi"))?;
    runtime.update(1, 1)?;
    let mut expected = ScriptRandom::seeded(17);
    let mut parameters = [0; 128];
    for (i, value) in [1161f32, 16., 1., 40., 5., 8., 1., 10.]
        .into_iter()
        .enumerate()
    {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    runtime.drawables_mut().insert(100, Drawable::default())?;
    runtime.drawables_mut().set_position(100, [640., 360., 0.]);
    let mut source = command(327);
    source.data[1] = 100;
    runtime.dispatch_command(2, source)?;
    runtime.dispatch_command(2, command(321))?;
    runtime.update(2, 1)?;
    let view = Projection::default();
    let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
    let first = mesh.projected_quad(0, &view).unwrap();
    assert_eq!([first[0].uv, first[3].uv], [[0.5, 0.], [0., 0.5]]);
    assert_eq!(first[0].color >> 24, 0);
    assert_random(&mut runtime, &expected);
    for frame in 3..=20 {
        runtime.update(frame, 1)?;
    }
    expected.next_integer();
    for _ in 0..4 {
        expected.next_float();
    }
    assert_random(&mut runtime, &expected);
    let mesh = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .clone();
    assert_eq!(mesh.projected_quad(0, &view).unwrap()[0].color >> 24, 255);
    let jitter = mesh.projected_quad(1, &view).unwrap();
    assert_ne!(jitter[0].position[1], jitter[1].position[1]);
    runtime.dispatch_command(2, command(322))?;
    runtime.update(21, 1)?;
    assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
    assert_eq!(
        runtime.drawables().get(1).unwrap().particle_mesh(),
        Some(&mesh)
    );
    runtime.drawables_mut().set_position(100, [650., 380., 0.]);
    runtime.dispatch_command(2, command(321))?;
    runtime.update(22, 1)?;
    let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
    let restarted = mesh.projected_quad(0, &view).unwrap();
    assert_eq!(
        [restarted[0].uv, restarted[3].uv],
        [first[0].uv, first[3].uv]
    );
    assert_eq!(restarted[0].color >> 24, 0);
    assert_eq!(restarted[0].position[0] - first[0].position[0], 10.);
    assert_eq!(restarted[0].position[1] - first[0].position[1], 20.);
    assert_random(&mut runtime, &expected);
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    Ok(())
}

#[test]
fn deterministic_emotions_preserve_randomness_task_controls_and_source_offsets() -> Result<()> {
    use katze_system2::graphics::Drawable;

    for (name, values, count, uv) in [
        (
            b"em_kyupin.ppi".as_slice(),
            [494f32, 100., 0., 48., 8., 5., 20., 5., 5.].as_slice(),
            1,
            [[0., 0.], [1., 1.]],
        ),
        (
            b"em_common.ppi".as_slice(),
            [782f32, 169., 1., 60., 5., 8.].as_slice(),
            8,
            [[0., 0.], [1., 1.]],
        ),
        (
            b"em_angry.ppi".as_slice(),
            [735f32, 192., 60., 4., 6., 70., 5., 5.].as_slice(),
            8,
            [[0., 0.], [1., 1.]],
        ),
        (
            b"em_double.ppi".as_slice(),
            [810f32, 181., 1., 60., 5., 5., 5., 5., 5.].as_slice(),
            8,
            [[0., 0.], [1., 1.]],
        ),
        (
            b"em_exclamation.ppi".as_slice(),
            [735f32, 159., 1., 60., 3., 5., 7., 60., 80.].as_slice(),
            8,
            [[0., 0.], [1., 1.]],
        ),
        (
            b"em_suprise.ppi".as_slice(),
            [804f32, 140., 1., 78., 10., 35.].as_slice(),
            8,
            [[0., 0.], [1., 1.]],
        ),
        (
            b"em_question.ppi".as_slice(),
            [719f32, 209., 1., 60., 5., 8., 10., 60., 80.].as_slice(),
            8,
            [[0., 0.], [1., 1.]],
        ),
        (
            b"em_silent.ppi".as_slice(),
            [804f32, 78., 1., 40., 13., 10., 80., 5., 5.].as_slice(),
            4,
            [[1., 0.], [0., 0.75]],
        ),
    ] {
        let mut runtime = runtime_with_count(plugin(name), count)?;
        runtime.update(1, 1)?;
        let expected = ScriptRandom::seeded(17);
        let mut parameters = [0; 128];
        for (i, value) in values.iter().copied().enumerate() {
            parameters[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        runtime.dispatch_command_with_buffers(
            2,
            command(325),
            &mut CommandBuffers {
                data1: Some(&mut parameters),
                ..Default::default()
            },
        )?;
        runtime.drawables_mut().insert(100, Drawable::default())?;
        runtime.drawables_mut().set_position(100, [640., 360., 0.]);
        let mut source = command(327);
        source.data[1] = 100;
        runtime.dispatch_command(2, source)?;
        runtime.dispatch_command(2, command(321))?;
        runtime.update(2, 1)?;
        let view = Projection::default();
        let first = runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .unwrap()
            .projected_quad(0, &view)
            .unwrap();
        assert_eq!(first[0].color >> 24, 0);
        assert_eq!([first[0].uv, first[3].uv], uv);
        for frame in 3..=30 {
            runtime.update(frame, 1)?;
        }
        let mesh = runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .unwrap()
            .clone();
        let held = mesh.projected_quad(0, &view).unwrap();
        assert_eq!(held[0].color >> 24, 255);
        runtime.dispatch_command(2, command(322))?;
        runtime.update(31, 1)?;
        assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
        assert_eq!(
            runtime.drawables().get(1).unwrap().particle_mesh(),
            Some(&mesh)
        );
        runtime.drawables_mut().set_position(100, [650., 380., 0.]);
        runtime.dispatch_command(2, command(321))?;
        runtime.update(32, 1)?;
        let restarted = runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .unwrap()
            .projected_quad(0, &view)
            .unwrap();
        assert_eq!(restarted[0].color >> 24, 0);
        for (i, shift) in [10., 20.].into_iter().enumerate() {
            assert!((restarted[0].position[i] - first[0].position[i] - shift).abs() < 0.0001);
        }
        assert_random(&mut runtime, &expected);
        runtime.dispatch_command(2, command(323))?;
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
fn note_groups_particles_shares_randomness_and_preserves_task_controls() -> Result<()> {
    use katze_system2::graphics::Drawable;

    let mut runtime = runtime(plugin(b"em_note.ppi"))?;
    runtime.update(1, 1)?;
    let mut expected = ScriptRandom::seeded(17);
    let mut parameters = [0; 128];
    for (i, value) in [2f32, 778., 214., 1., 54., 30., 60., 60.]
        .into_iter()
        .enumerate()
    {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    runtime.drawables_mut().insert(100, Drawable::default())?;
    runtime.drawables_mut().set_position(100, [640., 360., 0.]);
    let mut source = command(327);
    source.data[1] = 100;
    runtime.dispatch_command(2, source)?;
    runtime.dispatch_command(2, command(321))?;
    for _ in 0..72 {
        expected.next_float();
    }
    assert_random(&mut runtime, &expected);
    let view = Projection::default();
    runtime.update(2, 1)?;
    expected.next_integer();
    let first = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .projected_quad(0, &view)
        .unwrap();
    assert_eq!(first[0].color >> 24, 0);
    for frame in 3..=5 {
        runtime.update(frame, 1)?;
        expected.next_integer();
    }
    assert_random(&mut runtime, &expected);
    let mesh = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .clone();
    let moved = mesh.projected_quad(0, &view).unwrap();
    assert_ne!(moved[0].position, first[0].position);
    assert!(moved[0].color >> 24 > 0);
    assert_eq!(mesh.projected_quad(4, &view).unwrap()[0].color, u32::MAX);
    runtime.dispatch_command(2, command(322))?;
    runtime.update(6, 1)?;
    assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
    assert_eq!(
        runtime.drawables().get(1).unwrap().particle_mesh(),
        Some(&mesh)
    );
    assert_random(&mut runtime, &expected);
    runtime.drawables_mut().set_position(100, [650., 380., 0.]);
    runtime.dispatch_command(2, command(321))?;
    for _ in 0..72 {
        expected.next_float();
    }
    runtime.update(7, 1)?;
    expected.next_integer();
    let restarted = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .projected_quad(0, &view)
        .unwrap();
    assert_eq!(restarted[0].color >> 24, 0);
    assert_ne!(restarted[0].position, first[0].position);
    assert_random(&mut runtime, &expected);
    assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    Ok(())
}

#[test]
fn flower_burst_shares_both_random_streams_and_preserves_task_lifecycle() -> Result<()> {
    let mut runtime = runtime(plugin(b"ohanaburst.ppi"))?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (i, n) in [
        663f32, 248., 12., 280., 210., 40., 50., 25., 10., 30., 7., 20.,
    ]
    .into_iter()
    .enumerate()
    {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&n.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    runtime
        .drawables_mut()
        .insert(100, katze_system2::graphics::Drawable::default())?;
    runtime.drawables_mut().set_position(100, [640., 360., 0.]);
    let mut source = command(327);
    source.data[1] = 100;
    runtime.dispatch_command(2, source)?;
    runtime.dispatch_command(2, command(321))?;
    let mut expected = ScriptRandom::seeded(17);
    for _ in 0..16 {
        expected.next_integer();
    }
    for _ in 0..48 {
        expected.next_float();
    }
    assert_random(&mut runtime, &expected);
    for frame in 2..=30 {
        runtime.update(frame, 1)?;
        expected.next_integer();
    }
    assert_random(&mut runtime, &expected);
    let mesh = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .clone();
    let view = Projection::default();
    let quad = mesh.projected_quad(0, &view).unwrap();
    assert!(quad[0].color >> 24 > 0);
    assert_eq!(quad[3].uv[0] - quad[0].uv[0], 0.5);
    assert_eq!(quad[3].uv[1] - quad[0].uv[1], 0.5);
    runtime.dispatch_command(2, command(322))?;
    runtime.update(31, 1)?;
    assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
    assert_eq!(
        runtime.drawables().get(1).unwrap().particle_mesh(),
        Some(&mesh)
    );
    assert_random(&mut runtime, &expected);
    runtime.dispatch_command(2, command(321))?;
    for _ in 0..16 {
        expected.next_integer();
    }
    for _ in 0..48 {
        expected.next_float();
    }
    runtime.update(32, 1)?;
    expected.next_integer();
    assert_random(&mut runtime, &expected);
    assert_eq!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .unwrap()
            .projected_quad(0, &view)
            .unwrap()[0]
            .color
            >> 24,
        0
    );
    assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    Ok(())
}

#[test]
fn film_noise_culls_hidden_layers_ignores_source_motion_and_restarts_randomness() -> Result<()> {
    use katze_system2::{graphics::Drawable, host::graphics::TextureFilter};
    let mut runtime = runtime(plugin(b"filmnoise.ppi"))?;
    runtime.update(1, 1)?;
    runtime.drawables_mut().insert(100, Drawable::default())?;
    let mut source = command(327);
    source.data[1] = 100;
    runtime.dispatch_command(2, source)?;
    runtime.dispatch_command(2, command(321))?;
    let mut expected = ScriptRandom::seeded(17);
    for _ in 0..30 {
        expected.next_integer();
    }
    for _ in 0..22 {
        expected.next_float();
    }
    assert_random(&mut runtime, &expected);
    runtime.update(2, 1)?;
    expected.next_integer();
    let view = Projection::default();
    let first = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .projected_quad(2, &view)
        .unwrap();
    assert_eq!([first[0].uv, first[3].uv], [[0.75, 0.5], [1., 1.]]);
    assert_ne!(first[0].color, first[1].color);
    runtime
        .drawables_mut()
        .set_position(100, [1000., 1000., 0.]);
    runtime.update(3, 1)?;
    expected.next_integer();
    assert_random(&mut runtime, &expected);
    let mesh = runtime
        .drawables()
        .get(1)
        .unwrap()
        .particle_mesh()
        .unwrap()
        .clone();
    assert_eq!(mesh.projected_quad(2, &view).unwrap(), first);
    let identity = std::array::from_fn(|i| if i % 5 == 0 { 1. } else { 0. });
    assert_eq!(
        runtime
            .drawables_mut()
            .compose(&view, identity, TextureFilter::Point, None)?
            .commands
            .len(),
        2
    );
    runtime.dispatch_command(2, command(322))?;
    runtime.update(4, 1)?;
    assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
    assert_eq!(
        runtime.drawables().get(1).unwrap().particle_mesh(),
        Some(&mesh)
    );
    assert_random(&mut runtime, &expected);
    runtime.dispatch_command(2, command(321))?;
    for _ in 0..30 {
        expected.next_integer();
    }
    for _ in 0..22 {
        expected.next_float();
    }
    runtime.update(5, 1)?;
    expected.next_integer();
    assert_random(&mut runtime, &expected);
    assert_ne!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .unwrap()
            .projected_quad(2, &view)
            .unwrap(),
        first
    );
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    Ok(())
}

#[test]
fn scatter_effects_use_shared_randomness_and_preserve_task_lifecycle() -> Result<()> {
    for (name, values, integers, floats, uv, mesh_index, update_integers, update_floats) in [
        (
            b"asease.ppi".as_slice(),
            [782f32, 169., 62., 30., 15., 80., 120.].as_slice(),
            0,
            48,
            [[0., 0.], [1., 1.]],
            0,
            1,
            0,
        ),
        (
            b"kirakira.ppi".as_slice(),
            [607f32, 101., 21., 140., 50., 180., 10., 30.].as_slice(),
            4,
            16,
            [[0., 0.5], [0.5, 1.]],
            0,
            1,
            0,
        ),
        (
            b"warukira.ppi".as_slice(),
            [671f32, 193., 54., 230., 40., 190., 20., 15.].as_slice(),
            0,
            32,
            [[0., 0.], [1., 1.]],
            0,
            1,
            0,
        ),
        (
            b"dark.ppi".as_slice(),
            [570f32, 220., 20., 40., 50., 0.].as_slice(),
            8,
            72,
            [[0., 0.], [0.5, 0.5]],
            0,
            0,
            0,
        ),
        (
            b"dark_tri.ppi".as_slice(),
            [640f32, 250., 496., 530., 784., 530., 20., 40., 80., 0.].as_slice(),
            8,
            72,
            [[0., 0.], [0.5, 0.5]],
            0,
            0,
            0,
        ),
        (
            b"swordspark.ppi".as_slice(),
            [590f32, 347., 25., 13., 1., 1., 5., 30., 60.].as_slice(),
            32,
            64,
            [[0., 0.], [0.5, 0.5]],
            0,
            0,
            0,
        ),
        (
            b"sakura.ppi".as_slice(),
            [8f32, 20., 120., 500., 0.].as_slice(),
            14,
            43,
            [[0., 0.], [0.5, 0.5]],
            0,
            1,
            3,
        ),
        (
            b"hadou.ppi".as_slice(),
            [4f32, 640., 360., 1., 800., 50., 50., 20., 120., 220.].as_slice(),
            0,
            0,
            [[0., 0.], [1., 1.]],
            0,
            0,
            0,
        ),
        (
            b"concent.ppi".as_slice(),
            [4f32, 50., 15., 800., 345., 1500., 900.].as_slice(),
            4,
            4,
            [[0., 0.], [1., 1.]],
            3,
            1,
            0,
        ),
        (
            b"energy.ppi".as_slice(),
            [
                -40f32, 390., 640., 780., 90., 30., 600., 120., 40., 50., 30.,
            ]
            .as_slice(),
            8,
            40,
            [[0., 0.], [0.5, 0.5]],
            0,
            96,
            0,
        ),
        (
            b"digi.ppi".as_slice(),
            [
                640f32, 730., 640., -50., 42., 50., 50., 100., 50., 250., 5., 1000., 200., 1.,
            ]
            .as_slice(),
            48,
            72,
            [[0., 0.], [0.5, 0.5]],
            0,
            0,
            0,
        ),
        (
            b"digiring.ppi".as_slice(),
            [
                640f32, 730., 640., -180., 47., 10., 10., 50., 50., 250., 30., 350., 1000., 200.,
                1.,
            ]
            .as_slice(),
            32,
            64,
            [[0., 0.], [0.5, 0.5]],
            0,
            0,
            0,
        ),
        (
            b"rising4.ppi".as_slice(),
            [580f32, 500., 0., 40., 0., 0., 580., -40., 0.].as_slice(),
            0,
            1,
            [[0., 0.5], [0.5, 1.]],
            0,
            0,
            4,
        ),
        (
            b"rising3.ppi".as_slice(),
            [640f32, 360., 0., 80., 1., 15., 640., -80., 0.].as_slice(),
            0,
            1,
            [[0., 0.5], [0.5, 1.]],
            0,
            0,
            4,
        ),
        (
            b"em_shy.ppi".as_slice(),
            [
                10f32, 30., 0., 90., 15., 10., 20., 10., 15., 100., 100., 612., 165., 652., 165.,
                60., 60., 0.,
            ]
            .as_slice(),
            32,
            78,
            [[0., 0.], [0.5, 0.5]],
            0,
            1,
            0,
        ),
    ] {
        let mut runtime = runtime(plugin(name))?;
        runtime.update(1, 1)?;
        let mut parameters = [0; 128];
        for (i, n) in values.iter().copied().enumerate() {
            parameters[i * 4..i * 4 + 4].copy_from_slice(&n.to_le_bytes());
        }
        runtime.dispatch_command_with_buffers(
            2,
            command(325),
            &mut CommandBuffers {
                data1: Some(&mut parameters),
                ..Default::default()
            },
        )?;
        runtime
            .drawables_mut()
            .insert(100, katze_system2::graphics::Drawable::default())?;
        runtime.drawables_mut().set_position(100, [640., 360., 0.]);
        let mut source = command(327);
        source.data[1] = 100;
        runtime.dispatch_command(2, source)?;
        runtime.dispatch_command(2, command(321))?;
        let mut expected = ScriptRandom::seeded(17);
        for _ in 0..integers {
            expected.next_integer();
        }
        for _ in 0..floats {
            expected.next_float();
        }
        assert_random(&mut runtime, &expected);
        for frame in 2..=10 {
            runtime.update(frame, 1)?;
            for _ in 0..update_integers {
                expected.next_integer();
            }
            for _ in 0..update_floats {
                expected.next_float();
            }
        }
        assert_random(&mut runtime, &expected);
        let mesh = runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .unwrap()
            .clone();
        let quad = mesh
            .projected_quad(mesh_index, &Projection::default())
            .unwrap();
        assert!(quad[0].color >> 24 > 0);
        assert_eq!([quad[0].uv, quad[3].uv], uv);
        runtime.dispatch_command(2, command(322))?;
        runtime.update(11, 1)?;
        assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
        assert_eq!(
            runtime.drawables().get(1).unwrap().particle_mesh(),
            Some(&mesh)
        );
        assert_random(&mut runtime, &expected);
        if matches!(name, b"concent.ppi" | b"hadou.ppi") {
            let value = parameters[20..24].to_vec();
            parameters[20..24].fill(0);
            runtime.dispatch_command_with_buffers(
                2,
                command(325),
                &mut CommandBuffers {
                    data1: Some(&mut parameters),
                    ..Default::default()
                },
            )?;
            assert!(runtime.dispatch_command(2, command(321)).is_err());
            assert_eq!(runtime.dispatch_command(2, command(324))?, 0);
            assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
            assert_random(&mut runtime, &expected);
            parameters[20..24].copy_from_slice(&value);
            runtime.dispatch_command_with_buffers(
                2,
                command(325),
                &mut CommandBuffers {
                    data1: Some(&mut parameters),
                    ..Default::default()
                },
            )?;
        }
        runtime.dispatch_command(2, command(321))?;
        for _ in 0..integers {
            expected.next_integer();
        }
        // 曲线分支使用共享整数序列，重启时的浮点消费量随其当前位置变化。
        let restart_floats = if name == b"em_shy.ppi" { 80 } else { floats };
        for _ in 0..restart_floats {
            expected.next_float();
        }
        runtime.update(12, 1)?;
        for _ in 0..update_integers {
            expected.next_integer();
        }
        for _ in 0..update_floats {
            expected.next_float();
        }
        assert_random(&mut runtime, &expected);
        let restarted = runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .unwrap()
            .projected_quad(mesh_index, &Projection::default())
            .unwrap();
        if matches!(
            name,
            b"digi.ppi"
                | b"digiring.ppi"
                | b"rising4.ppi"
                | b"rising3.ppi"
                | b"sakura.ppi"
                | b"swordspark.ppi"
        ) {
            assert!(restarted[0].color >> 24 > 0);
        } else {
            assert_eq!(restarted[0].color >> 24, 0);
        }
        assert_ne!(restarted[0].position, quad[0].position);
        assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
        runtime.dispatch_command(2, command(323))?;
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
fn protect_initializes_without_a_flash_and_preserves_blending_when_restarted() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"protect.ppi"), 26)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (i, value) in [390f32, 360., 170., -400., 400., 0.]
        .into_iter()
        .enumerate()
    {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    let expected = ScriptRandom::seeded(17);
    for start in [2, 202] {
        runtime.dispatch_command(2, command(321))?;
        let drawable = runtime.drawables().get(1).unwrap();
        assert_eq!(drawable.blend_mode(), u32::from(start != 2));
        let mesh = drawable.particle_mesh().unwrap();
        let quad = mesh.projected_quad(1, &Projection::default()).unwrap();
        assert!(quad.iter().all(|v| v.position == quad[0].position));
        for frame in start..start + 200 {
            runtime.update(frame, 1)?;
        }
        let drawable = runtime.drawables().get(1).unwrap();
        assert_eq!(drawable.blend_mode(), 1);
        let quad = drawable
            .particle_mesh()
            .unwrap()
            .projected_quad(13, &Projection::default())
            .unwrap();
        assert!(quad.iter().all(|v| v.color >> 24 == 0));
        assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
        assert_random(&mut runtime, &expected);
        runtime.dispatch_command(2, command(322))?;
        assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
    }
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    Ok(())
}

#[test]
fn ice_uses_additive_transparent_start_shared_randomness_and_task_controls() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"o_150102.ppi"), 21)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (i, n) in [210f32, 560., 900., -800., 15., 10.]
        .into_iter()
        .enumerate()
    {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&n.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    let mut expected = ScriptRandom::seeded(17);
    for frame in [2, 20] {
        runtime.dispatch_command(2, command(321))?;
        for _ in 0..14 {
            expected.next_integer();
            expected.next_float();
        }
        assert_random(&mut runtime, &expected);
        let drawable = runtime.drawables().get(1).unwrap();
        assert_eq!(drawable.blend_mode(), 1);
        let mesh = drawable.particle_mesh().unwrap();
        assert!((0..21).all(|i| {
            mesh.projected_quad(i, &Projection::default())
                .unwrap()
                .iter()
                .all(|v| v.color >> 24 == 0)
        }));
        runtime.update(frame, 1)?;
        for _ in 0..14 {
            expected.next_integer();
        }
        for _ in 0..140 {
            expected.next_float();
        }
        assert_random(&mut runtime, &expected);
        let mesh = runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .unwrap()
            .clone();
        assert!(
            (7..21).any(
                |i| mesh.projected_quad(i, &Projection::default()).unwrap()[0].color >> 24 > 0
            )
        );
        runtime.dispatch_command(2, command(322))?;
        runtime.update(frame + 1, 1)?;
        let drawable = runtime.drawables().get(1).unwrap();
        assert_eq!(drawable.display(), 0);
        assert_eq!(drawable.particle_mesh(), Some(&mesh));
        assert_random(&mut runtime, &expected);
    }
    assert_eq!(runtime.dispatch_command(2, command(324))?, 0);
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    Ok(())
}

#[test]
fn star_registers_with_transparent_start_configured_emission_and_restart_randomness() -> Result<()>
{
    let mut runtime = runtime_with_count(plugin(b"star.ppi"), 140)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (i, n) in [0f32, 620., 640., 100., 15., 10., 100., 5.]
        .into_iter()
        .enumerate()
    {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&n.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    let mut expected = ScriptRandom::seeded(17);
    let view = Projection::default();
    for start in [2, 300] {
        runtime.dispatch_command(2, command(321))?;
        for _ in 0..133 {
            expected.next_integer();
            expected.next_float();
        }
        assert_random(&mut runtime, &expected);
        let drawable = runtime.drawables().get(1).unwrap();
        assert_eq!(drawable.blend_mode(), 1);
        assert!((0..140).all(|i| {
            drawable
                .particle_mesh()
                .unwrap()
                .projected_quad(i, &view)
                .unwrap()[0]
                .color
                >> 24
                == 0
        }));
        runtime.update(start, 1)?;
        for _ in 0..42 {
            expected.next_integer();
        }
        for _ in 0..420 {
            expected.next_float();
        }
        assert_random(&mut runtime, &expected);
        let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
        assert!((7..140).any(|i| mesh.projected_quad(i, &view).unwrap()[0].color >> 24 > 0));
        runtime.dispatch_command(2, command(322))?;
        runtime.update(start + 1, 1)?;
        assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
        assert_random(&mut runtime, &expected);
    }
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    runtime.destroy(1)?;
    assert!(runtime.drawables().get(1).is_none());
    Ok(())
}

#[test]
fn scene_sparkle_initializes_transparently_and_restarts_with_shared_randomness() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"s_040101.ppi"), 1)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (i, n) in [
        9f32, 12.5, -8., -35., 220., 137., 7.8, 782., 169., 44., -120., -60., -3., 137., 15.25,
        7.8, 0., 3.5, 45., 1.,
    ]
    .into_iter()
    .enumerate()
    {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&n.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    let mut expected = ScriptRandom::seeded(17);
    let view = Projection::default();
    let mut positions = Vec::new();
    for start in [2, 20] {
        runtime.dispatch_command(2, command(321))?;
        for _ in 0..5 {
            expected.next_integer();
        }
        for _ in 0..21 {
            expected.next_float();
        }
        assert_random(&mut runtime, &expected);
        assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
        let drawable = runtime.drawables().get(1).unwrap();
        assert_eq!(drawable.blend_mode(), 1);
        let quad = drawable
            .particle_mesh()
            .unwrap()
            .projected_quad(0, &view)
            .unwrap();
        assert!(quad.iter().all(|v| v.color >> 24 == 0));
        positions.push(quad[0].position);
        for frame in start..=start + 4 {
            runtime.update(frame, 1)?;
        }
        let mesh = runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .unwrap()
            .clone();
        let quad = mesh.projected_quad(0, &view).unwrap();
        assert_eq!(quad[0].color >> 24, 73);
        assert_eq!(
            [quad[0].uv, quad[3].uv],
            if start == 2 {
                [[0., 0.], [0.5, 0.5]]
            } else {
                [[0., 0.5], [0.5, 1.]]
            }
        );
        runtime.dispatch_command(2, command(322))?;
        runtime.update(start + 5, 1)?;
        assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
        assert_eq!(
            runtime.drawables().get(1).unwrap().particle_mesh(),
            Some(&mesh)
        );
        assert_random(&mut runtime, &expected);
    }
    assert_ne!(positions[0], positions[1]);
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    Ok(())
}

#[test]
fn spark_path_variant_registers_restarts_stops_and_rejects_unknown_layouts() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"spark.ppi"), 3)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (i, n) in [
        125f32, -70., 530., 410., 65., 15., 3., 8., 5., 20., 70., 2., 80., 60., 1., 0., 1.,
    ]
    .into_iter()
    .enumerate()
    {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&n.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    let view = Projection::default();
    let mut starts = Vec::new();
    for start in [2, 20] {
        runtime.dispatch_command(2, command(321))?;
        assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
        let drawable = runtime.drawables().get(1).unwrap();
        assert_eq!(drawable.blend_mode(), 1);
        let quad = drawable
            .particle_mesh()
            .unwrap()
            .projected_quad(0, &view)
            .unwrap();
        assert!(quad.iter().all(|v| v.color >> 24 == 0));
        starts.push(quad[0].position);
        for now in start..=start + 5 {
            runtime.update(now, 1)?;
        }
        assert!(
            runtime
                .drawables()
                .get(1)
                .unwrap()
                .particle_mesh()
                .unwrap()
                .projected_quad(0, &view)
                .unwrap()[0]
                .color
                >> 24
                != 0
        );
        runtime.dispatch_command(2, command(322))?;
        let random = runtime.host_mut().random.clone();
        runtime.update(start + 6, 1)?;
        assert_random(&mut runtime, &random);
        assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
    }
    assert_ne!(starts[0], starts[1]);
    runtime.destroy(1)?;
    assert!(runtime.drawables().get(1).is_none());

    let mut other = plugin(b"spark.ppi");
    other[400..403].copy_from_slice(&[0x6a, 0x41, 0xe8]);
    assert!(runtime_with_count(other, 3)?.update(1, 1).is_err());
    Ok(())
}

#[test]
fn legacy_spark_updates_all_quads_and_reads_duration_during_playback() -> Result<()> {
    let mut positions = Vec::new();
    for name in [b"spark.ppi".as_slice(), b"spark_ex.ppi"] {
        let mut bytes = plugin(name);
        bytes[340..344].copy_from_slice(&0x1090u32.to_le_bytes());
        bytes[400..403].copy_from_slice(&[0x6a, 0x40, 0xe8]);
        let mut runtime = runtime_with_count(bytes, 8)?;
        runtime.update(1, 1)?;
        let mut parameters = [0; 128];
        for (i, value) in [40f32, 640., 360., 20., 75.].into_iter().enumerate() {
            parameters[4 * i..4 * i + 4].copy_from_slice(&value.to_le_bytes());
        }
        let mut write_parameters =
            |runtime: &mut Runtime<GraphicsFactory<KcsFactory<Programs>>>, duration: f32| {
                parameters[..4].copy_from_slice(&duration.to_le_bytes());
                runtime.dispatch_command_with_buffers(
                    2,
                    command(325),
                    &mut CommandBuffers {
                        data1: Some(&mut parameters),
                        ..Default::default()
                    },
                )
            };
        let alpha = |runtime: &Runtime<GraphicsFactory<KcsFactory<Programs>>>, index| {
            runtime
                .drawables()
                .get(1)
                .unwrap()
                .particle_mesh()
                .unwrap()
                .projected_quad(index, &Projection::default())
                .unwrap()[0]
                .color
                >> 24
        };
        write_parameters(&mut runtime, 40.)?;
        runtime.dispatch_command(2, command(321))?;
        assert_eq!(alpha(&runtime, 7), 0);
        runtime.update(2, 1)?;
        assert_eq!(alpha(&runtime, 7), 255);
        runtime.update(8, 6)?;
        positions.push(
            runtime
                .drawables()
                .get(1)
                .unwrap()
                .particle_mesh()
                .unwrap()
                .projected_quad(7, &Projection::default())
                .unwrap()[0]
                .position,
        );
        write_parameters(&mut runtime, 8.)?;
        runtime.update(9, 1)?;
        assert_eq!(alpha(&runtime, 7), 255);
        runtime.update(10, 1)?;
        assert_eq!(alpha(&runtime, 7), 0);
    }
    assert_ne!(positions[0], positions[1]);
    Ok(())
}

#[test]
fn arrow_recycles_trails_and_preserves_the_unused_quad() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"s_arrow.ppi"), 5)?;
    runtime.update(1, 1)?;
    let quad = |runtime: &Runtime<GraphicsFactory<KcsFactory<Programs>>>, index| {
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .unwrap()
            .projected_quad(index, &Projection::default())
            .unwrap()
    };
    let unused = quad(&runtime, 4);
    let mut parameters = [0; 128];
    for (i, value) in [4f32, 100., 120., 240., 150., 40., 9.]
        .into_iter()
        .enumerate()
    {
        parameters[4 * i..4 * i + 4].copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    runtime.dispatch_command(2, command(321))?;
    assert_eq!(quad(&runtime, 0)[0].color >> 24, 128);
    assert_eq!(quad(&runtime, 1)[0].color >> 24, 0);
    runtime.update(2, 1)?;
    assert_eq!(quad(&runtime, 1)[0].color >> 24, 255);
    runtime.update(5, 3)?;
    assert_eq!(quad(&runtime, 1)[0].color >> 24, 0);
    runtime.update(6, 1)?;
    assert_eq!(quad(&runtime, 1)[0].color >> 24, 255);
    assert_eq!(quad(&runtime, 4), unused);
    Ok(())
}

#[test]
fn assault_prefills_half_the_particles_and_admits_one_more_per_update() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"s_040102.ppi"), 4)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (i, value) in [100f32, 120., 240., 150., 40., 0., 3., 9., 4., 1.]
        .into_iter()
        .enumerate()
    {
        parameters[4 * i..4 * i + 4].copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    let alphas = |runtime: &Runtime<GraphicsFactory<KcsFactory<Programs>>>| {
        let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
        std::array::from_fn::<_, 4, _>(|i| {
            mesh.projected_quad(i, &Projection::default()).unwrap()[0].color >> 24
        })
    };
    runtime.dispatch_command(2, command(321))?;
    assert_eq!(alphas(&runtime), [0, 0, 0, 0]);
    runtime.update(2, 1)?;
    assert_eq!(alphas(&runtime), [0, 255, 0, 0]);
    runtime.update(3, 1)?;
    assert_eq!(alphas(&runtime), [85, 255, 85, 0]);
    runtime.update(4, 1)?;
    assert_eq!(alphas(&runtime), [170, 255, 170, 85]);
    Ok(())
}

#[test]
fn erase_updates_every_quad_and_does_not_restart_after_fade_out() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"erase.ppi"), 2)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (slot, value) in parameters.chunks_exact_mut(4).zip([
        1f32, 40., 20., 150., -20., 175., -35., 260., 21., 80., 160., 95., 48., 20., 8., 3., 4.,
        5., 20., 0.,
    ]) {
        slot.copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    let alphas = |runtime: &Runtime<GraphicsFactory<KcsFactory<Programs>>>| {
        let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
        std::array::from_fn::<_, 2, _>(|i| {
            mesh.projected_quad(i, &Projection::default()).unwrap()[0].color >> 24
        })
    };
    runtime.dispatch_command(2, command(321))?;
    assert_eq!(alphas(&runtime), [0, 0]);
    runtime.update(2, 1)?;
    assert_eq!(alphas(&runtime), [0, 0]);
    runtime.update(2, 1)?;
    assert_eq!(alphas(&runtime), [42, 42]);
    for tick in 3..=22 {
        runtime.update(tick, 1)?;
    }
    assert_eq!(alphas(&runtime), [0, 0]);
    runtime.update(200, 1)?;
    assert_eq!(alphas(&runtime), [0, 0]);
    Ok(())
}

#[test]
fn radial_ice_variants_use_distinct_opacity_after_admitting_trails() -> Result<()> {
    for (name, opacity) in [(b"ice.ppi".as_slice(), 64u32), (b"ice2.ppi", 127)] {
        let extended = name == b"ice2.ppi";
        let mut bytes = plugin(name);
        if extended {
            bytes[340..344].copy_from_slice(&0x1090u32.to_le_bytes());
            bytes[400..403].copy_from_slice(&[0x6a, 0x48, 0xe8]);
        }
        let mut runtime = runtime_with_count(bytes, 9)?;
        runtime.update(1, 1)?;
        let mut parameters = [0; 128];
        for (slot, value) in parameters.chunks_exact_mut(4).zip([
            2f32,
            100.,
            30.,
            1.,
            0.,
            -500.,
            if extended { 127. } else { 0. },
        ]) {
            slot.copy_from_slice(&value.to_le_bytes());
        }
        runtime.dispatch_command_with_buffers(
            2,
            command(325),
            &mut CommandBuffers {
                data1: Some(&mut parameters),
                ..Default::default()
            },
        )?;
        let alphas = |runtime: &Runtime<GraphicsFactory<KcsFactory<Programs>>>| {
            let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
            std::array::from_fn::<_, 9, _>(|i| {
                mesh.projected_quad(i, &Projection::default()).unwrap()[0].color >> 24
            })
        };
        runtime.dispatch_command(2, command(321))?;
        let untouched = alphas(&runtime)[8];
        assert_eq!(alphas(&runtime)[..8], [0; 8]);
        runtime.update(2, 1)?;
        let flying = alphas(&runtime);
        assert_eq!([flying[0], flying[4]], [opacity, 32]);
        for tick in [202, 203, 204] {
            runtime.update(tick, 1)?;
        }
        let flashed = alphas(&runtime);
        assert!(flashed[4..8].iter().all(|&alpha| alpha == 0));
        assert_eq!(flashed[8], untouched);
        if extended {
            runtime.update(210, 1)?;
            assert_eq!(alphas(&runtime)[0], 0);
        }
    }
    Ok(())
}

#[test]
fn arc_spark_fades_and_respawns_through_the_particle_task() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"a_spark.ppi"), 4)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    let values = [
        0f32, 200., 200., 500., 220., 3., 90., 2., 2., 2., 50., 5., 30., 1., 30., 0.,
    ];
    for (slot, value) in parameters.chunks_exact_mut(4).zip(values) {
        slot.copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    runtime.dispatch_command(2, command(321))?;
    let first = |runtime: &Runtime<GraphicsFactory<KcsFactory<Programs>>>| {
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .unwrap()
            .projected_quad(0, &Projection::default())
            .unwrap()[0]
    };
    let initial = first(&runtime);
    assert_eq!(initial.color >> 24, 0);
    let alpha = [0, 127, 255, 255, 255, 255, 255, 127, 0, 0, 0, 127];
    for (index, expected) in alpha.into_iter().enumerate() {
        runtime.update(index as u32 + 2, 1)?;
        assert_eq!(first(&runtime).color >> 24, expected, "update {index}");
    }
    assert_ne!(first(&runtime).position, initial.position);
    runtime.dispatch_command(2, command(322))?;
    let random = runtime.host_mut().random.clone();
    runtime.update(14, 1)?;
    assert_random(&mut runtime, &random);
    assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
    Ok(())
}

#[test]
fn fall_spark_reuses_its_trail_during_zero_delta_updates() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"fall_spark.ppi"), 3)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (slot, value) in parameters
        .chunks_exact_mut(4)
        .zip([2f32, 100., 100., 60., 1.])
    {
        slot.copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    runtime.dispatch_command(2, command(321))?;
    let alpha = |runtime: &Runtime<GraphicsFactory<KcsFactory<Programs>>>, index| {
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .unwrap()
            .projected_quad(index, &Projection::default())
            .unwrap()[0]
            .color
            >> 24
    };
    for expected in [100, 96, 93, 90, 86, 0, 100] {
        runtime.update(2, 1)?;
        assert_eq!(alpha(&runtime, 0), 190);
        assert_eq!(alpha(&runtime, 1), expected);
    }
    Ok(())
}

#[test]
fn happy_moves_on_zero_delta_without_advancing_the_fade() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"happy.ppi"), 1)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (slot, value) in parameters
        .chunks_exact_mut(4)
        .zip([140f32, 120., 110., 135., 4., 60., 80., 100.])
    {
        slot.copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    runtime.dispatch_command(2, command(321))?;
    let vertex = |runtime: &Runtime<GraphicsFactory<KcsFactory<Programs>>>| {
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .unwrap()
            .projected_quad(0, &Projection::default())
            .unwrap()[0]
    };
    let origin = vertex(&runtime);
    assert_eq!(origin.color, 0x00ff_ffeb);
    for _ in 0..120 {
        runtime.update(2, 1)?;
        if vertex(&runtime).position != origin.position {
            break;
        }
    }
    assert_ne!(vertex(&runtime).position, origin.position);
    runtime.update(2, 1)?;
    let before = vertex(&runtime);
    runtime.update(2, 1)?;
    let after = vertex(&runtime);
    assert_ne!(after.position, before.position);
    assert_eq!(after.color, before.color);

    runtime.update(32, 1)?;
    runtime.update(32, 1)?;
    assert!(vertex(&runtime).color >> 24 > after.color >> 24);
    Ok(())
}

#[test]
fn scene_shards_use_three_groups_and_preserve_the_final_face_alpha() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"o_150101.ppi"), 19)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    let group = [640f32, 360., 700., 360., 80., 0., 2.];
    for (slot, value) in parameters.chunks_exact_mut(4).zip(group.repeat(3)) {
        slot.copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    runtime.dispatch_command(2, command(321))?;
    let vertex = |rt: &Runtime<GraphicsFactory<KcsFactory<Programs>>>, index| {
        rt.drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .unwrap()
            .projected_quad(index, &Projection::default())
            .unwrap()[0]
    };
    let max_alpha = |rt: &_, group: usize| {
        (group * 6..group * 6 + 6)
            .map(|index| vertex(rt, index).color >> 24)
            .max()
            .unwrap()
    };
    let extra = vertex(&runtime, 18);
    runtime.update(2, 1)?;
    runtime.update(2, 1)?;
    let before = vertex(&runtime, 0);
    runtime.update(2, 1)?;
    assert_ne!(vertex(&runtime, 0).position, before.position);
    for group in 0..3 {
        assert_eq!(max_alpha(&runtime, group), 51);
    }
    for now in [8, 8, 20, 20, 32, 32, 44, 44, 44] {
        runtime.update(now, 1)?;
    }
    for group in 0..3 {
        assert_eq!(max_alpha(&runtime, group), 10);
    }
    assert_eq!(vertex(&runtime, 18), extra);
    runtime.dispatch_command(2, command(321))?;
    assert_eq!(max_alpha(&runtime, 0), 0);
    Ok(())
}

#[test]
fn scene_light_rises_on_zero_delta_and_respawns_after_fading() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"a_light.ppi"), 1)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (slot, value) in parameters.chunks_exact_mut(4).zip([330f32, 180., 100.]) {
        slot.copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    runtime.dispatch_command(2, command(321))?;
    let sample = |runtime: &Runtime<GraphicsFactory<KcsFactory<Programs>>>| {
        let drawable = runtime.drawables().get(1).unwrap();
        let vertex = drawable
            .particle_mesh()
            .unwrap()
            .projected_quad(0, &Projection::default())
            .unwrap()[0];
        (drawable.blend_mode(), vertex.color, vertex.position)
    };
    let (mode, color, origin) = sample(&runtime);
    assert_eq!(mode, 1);
    assert_eq!(color & 0xffff_00ff, 0x0096_0014);
    runtime.update(2, 1)?;
    let (_, _, moving) = sample(&runtime);
    runtime.update(2, 1)?;
    assert_ne!(sample(&runtime).2[1], moving[1]);
    runtime.update(130, 1)?;
    runtime.update(131, 1)?;
    assert_eq!(sample(&runtime).1 >> 24, 180);
    runtime.update(162, 1)?;
    runtime.update(163, 1)?;
    let (_, faded, fade_end) = sample(&runtime);
    assert_eq!(faded >> 24, 0);
    assert_eq!(fade_end[0], origin[0]);
    runtime.update(164, 1)?;
    let (_, respawned, new_position) = sample(&runtime);
    assert_eq!(respawned >> 24, 0);
    assert_ne!(new_position[0], origin[0]);
    Ok(())
}

#[test]
fn scene_wind_emits_and_retires_trails_without_touching_the_remainder() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"a_wind.ppi"), 7)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (slot, value) in parameters.chunks_exact_mut(4).zip([
        3f32, 410., 240., 660., 390., 12., 30., 60., 80., 40., 50., 50., 50., 3., 30.,
    ]) {
        slot.copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    let quad = |runtime: &Runtime<GraphicsFactory<KcsFactory<Programs>>>, index| {
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .unwrap()
            .projected_quad(index, &Projection::default())
            .unwrap()
    };
    runtime.dispatch_command(2, command(321))?;
    let remainder = quad(&runtime, 6);
    assert!((0..6).all(|i| quad(&runtime, i)[0].color >> 24 == 0));
    let mut emitted = None;
    for tick in 2..160 {
        runtime.update(tick, 1)?;
        if let Some(slot) = (2..6).find(|&i| quad(&runtime, i)[0].color == 0xffff_1e1e) {
            emitted = Some((tick, slot));
            break;
        }
    }
    let (tick, slot) = emitted.expect("the seeded update should emit a wind trail");
    assert!((0..2).all(|i| quad(&runtime, i)[0].color >> 24 == 0));
    runtime.update(tick + 60, 1)?;
    assert_eq!(quad(&runtime, slot)[0].color >> 24, 0);
    assert_eq!(quad(&runtime, 6), remainder);
    Ok(())
}

#[test]
fn scene_magic_retains_module_activation_across_effect_restarts() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"s_080102.ppi"), 3)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (slot, value) in parameters.chunks_exact_mut(4).zip([40f32, 80., 420.]) {
        slot.copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    let alphas = |runtime: &Runtime<GraphicsFactory<KcsFactory<Programs>>>| {
        let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
        std::array::from_fn::<_, 3, _>(|i| {
            mesh.projected_quad(i, &Projection::default()).unwrap()[0].color >> 24
        })
    };
    runtime.dispatch_command(2, command(321))?;
    runtime.update(2, 1)?;
    runtime.update(3, 1)?;
    assert_eq!(alphas(&runtime), [3, 3, 0]);
    for tick in 4..=83 {
        runtime.update(tick, 1)?;
    }
    assert_eq!(alphas(&runtime), [255, 255, 255]);
    runtime.update(84, 1)?;
    assert_eq!(alphas(&runtime), [0, 0, 255]);
    runtime.update(85, 1)?;
    assert_eq!(alphas(&runtime), [0, 0, 0]);
    runtime.dispatch_command(2, command(321))?;
    runtime.update(86, 1)?;
    runtime.update(87, 1)?;
    assert_eq!(alphas(&runtime), [3, 3, 3]);
    Ok(())
}

#[test]
fn thunder_finishes_hides_and_preserves_module_randomness_across_restarts() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"thunder.ppi"), 3)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (i, n) in [3f32, 640., 360., 100., 4., 3., 5.].into_iter().enumerate() {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&n.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    let view = Projection::default();
    let mut expected = ScriptRandom::seeded(17);
    for (start, region) in [(2, 0.25), (30, 0.75)] {
        runtime.dispatch_command(2, command(321))?;
        expected.next_float();
        assert_random(&mut runtime, &expected);
        let drawable = runtime.drawables().get(1).unwrap();
        assert_eq!(drawable.blend_mode(), 1);
        let quad = drawable
            .particle_mesh()
            .unwrap()
            .projected_quad(0, &view)
            .unwrap();
        assert_eq!(quad[0].uv, [region, 0.]);
        assert_eq!(quad[0].color >> 24, 0);
        let mut visible = false;
        for now in start..start + 24 {
            runtime.update(now, 1)?;
            let drawable = runtime.drawables().get(1).unwrap();
            visible |= drawable
                .particle_mesh()
                .unwrap()
                .projected_quad(0, &view)
                .unwrap()[0]
                .color
                >> 24
                != 0;
        }
        assert!(visible);
        assert_eq!(runtime.dispatch_command(2, command(324))?, 0);
        assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
        assert_random(&mut runtime, &expected);
    }
    runtime.dispatch_command(2, command(321))?;
    expected.next_float();
    runtime.dispatch_command(2, command(322))?;
    runtime.update(60, 1)?;
    assert_random(&mut runtime, &expected);
    assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
    runtime.destroy(1)?;
    assert!(runtime.drawables().get(1).is_none());
    Ok(())
}

#[test]
fn dash_keeps_module_activation_across_restarts_and_preserves_task_controls() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"dash.ppi"), 3)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (i, n) in [1f32, 200., 40., 90., 1280., 360., 50.]
        .into_iter()
        .enumerate()
    {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&n.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    let view = Projection::default();
    for (start, last_alpha) in [(2, 0), (30, 50)] {
        runtime.dispatch_command(2, command(321))?;
        assert_eq!(runtime.drawables().get(1).unwrap().blend_mode(), 1);
        let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
        assert!((0..3).all(|i| {
            mesh.projected_quad(i, &view)
                .unwrap()
                .iter()
                .all(|v| v.color >> 24 == 0)
        }));
        runtime.update(start, 1)?;
        let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
        let first = mesh.projected_quad(0, &view).unwrap();
        assert_eq!(first[0].color >> 24, 50);
        assert_eq!(
            mesh.projected_quad(2, &view).unwrap()[0].color >> 24,
            last_alpha
        );
        assert!(
            first
                .iter()
                .all(|v| v.position.iter().all(|n| n.is_finite()))
        );
        for now in start + 1..start + 20 {
            runtime.update(now, 1)?;
        }
        runtime.dispatch_command(2, command(322))?;
        let stopped = runtime.host_mut().random.clone();
        runtime.update(start + 20, 1)?;
        assert_random(&mut runtime, &stopped);
        assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
    }
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    runtime.destroy(1)?;
    assert!(runtime.drawables().get(1).is_none());
    Ok(())
}

#[test]
fn mirror_initializes_colored_vertices_and_preserves_randomness_blending_and_task_controls()
-> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"mirror.ppi"), 3)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (i, value) in [
        640f32, 360., 90., 30., 2., 1., 400., 40., 100., 120., 30., 10., 30., 1.,
    ]
    .into_iter()
    .enumerate()
    {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    let view = Projection::default();
    for start in [2, 30] {
        runtime.dispatch_command_with_buffers(
            2,
            command(325),
            &mut CommandBuffers {
                data1: Some(&mut parameters),
                ..Default::default()
            },
        )?;
        let mut expected = runtime.host_mut().random.clone();
        for _ in 0..24 {
            expected.next_integer();
        }
        for _ in 0..27 {
            expected.next_float();
        }
        runtime.dispatch_command(2, command(321))?;
        assert_random(&mut runtime, &expected);
        let drawable = runtime.drawables().get(1).unwrap();
        assert_eq!(drawable.blend_mode(), 1);
        let quad = drawable
            .particle_mesh()
            .unwrap()
            .projected_quad(0, &view)
            .unwrap();
        assert_eq!(quad[0].color >> 24, 0);
        assert_ne!(quad[0].color & 0xffffff, 0xffffff);
        assert_eq!(quad[3].color, 0xffffff);
        for now in start..start + 3 {
            runtime.update(now, 1)?;
        }
        assert_random(&mut runtime, &expected);
        assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
        runtime.dispatch_command(2, command(322))?;
        runtime.update(start + 3, 1)?;
        assert_random(&mut runtime, &expected);
        assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
        parameters[52..56].fill(0);
    }
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    runtime.destroy(1)?;
    assert!(runtime.drawables().get(1).is_none());
    Ok(())
}

#[test]
fn radiate_registers_shared_random_births_and_restarts_and_releases_grouped_meshes() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"radiate.ppi"), 7)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (i, n) in [3f32, 1000., 640., 360., 200., 300., 1800.]
        .into_iter()
        .enumerate()
    {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&n.to_le_bytes());
    }
    let view = Projection::default();
    for start in [2, 20] {
        runtime.dispatch_command_with_buffers(
            2,
            command(325),
            &mut CommandBuffers {
                data1: Some(&mut parameters),
                ..Default::default()
            },
        )?;
        let mut expected = runtime.host_mut().random.clone();
        for _ in 0..6 {
            expected.next_float();
        }
        runtime.dispatch_command(2, command(321))?;
        assert_random(&mut runtime, &expected);
        let drawable = runtime.drawables().get(1).unwrap();
        assert_eq!(drawable.blend_mode(), 0);
        let mesh = drawable.particle_mesh().unwrap();
        for i in 0..6 {
            assert_eq!(mesh.projected_quad(i, &view).unwrap()[0].color >> 24, 0);
        }
        assert_eq!(mesh.projected_quad(6, &view).unwrap()[0].color, 0xffff_ffff);
        for now in start..start + 8 {
            runtime.update(now, 1)?;
        }
        assert_random(&mut runtime, &expected);
        let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
        assert!((2..6).any(|i| mesh.projected_quad(i, &view).unwrap()[0].color >> 24 != 0));
        assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
        runtime.dispatch_command(2, command(322))?;
        runtime.update(start + 8, 1)?;
        assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
        assert_random(&mut runtime, &expected);
    }
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    runtime.destroy(1)?;
    assert!(runtime.drawables().get(1).is_none());
    Ok(())
}

#[test]
fn ring_registers_grouped_trails_preserves_unused_quads_and_restarts_without_random_draws()
-> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"aoi.ppi"), 7)?;
    runtime.update(1, 1)?;
    let expected = runtime.host_mut().random.clone();
    let mut parameters = [0; 128];
    for (i, n) in [3f32, 420., 420., 1., 500., 5., 1., 25.]
        .into_iter()
        .enumerate()
    {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&n.to_le_bytes());
    }
    let view = Projection::default();
    for start in [2, 100] {
        runtime.dispatch_command_with_buffers(
            2,
            command(325),
            &mut CommandBuffers {
                data1: Some(&mut parameters),
                ..Default::default()
            },
        )?;
        runtime.dispatch_command(2, command(321))?;
        let drawable = runtime.drawables().get(1).unwrap();
        assert_eq!(drawable.blend_mode(), 1);
        let mesh = drawable.particle_mesh().unwrap();
        for i in 0..6 {
            assert_eq!(mesh.projected_quad(i, &view).unwrap()[0].color >> 24, 0);
        }
        assert_eq!(mesh.projected_quad(6, &view).unwrap()[0].color, 0xffffffff);
        for now in start..start + 80 {
            runtime.update(now, 1)?;
        }
        assert_random(&mut runtime, &expected);
        let drawable = runtime.drawables().get(1).unwrap();
        let mesh = drawable.particle_mesh().unwrap();
        for i in 0..6 {
            assert_eq!(mesh.projected_quad(i, &view).unwrap()[0].color >> 24, 0);
        }
        assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
        runtime.dispatch_command(2, command(322))?;
        runtime.update(start + 80, 1)?;
        assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
        assert_random(&mut runtime, &expected);
    }
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    runtime.destroy(1)?;
    assert!(runtime.drawables().get(1).is_none());
    Ok(())
}

#[test]
fn steam_prefills_alpha_and_preserves_task_controls_and_shared_randomness() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"steam.ppi"), 3)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (i, value) in [
        120f32, 80., 80., 90., 100., 70., 60., 50., 40., 10., 60., 0., 720., 1250., 720., 55., 1.,
        1.,
    ]
    .into_iter()
    .enumerate()
    {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    let view = Projection::default();
    for start in [2, 30] {
        let before = runtime.host_mut().random.clone();
        runtime.dispatch_command(2, command(321))?;
        let mut after = runtime.host_mut().random.clone();
        let mut before = before;
        assert_ne!(after.next_integer(), before.next_integer());
        assert_ne!(after.next_float(), before.next_float());
        let drawable = runtime.drawables().get(1).unwrap();
        assert_eq!(drawable.blend_mode(), 0);
        let mesh = drawable.particle_mesh().unwrap();
        assert_eq!(mesh.projected_quad(0, &view).unwrap()[0].color >> 24, 128);
        assert_eq!(mesh.projected_quad(1, &view).unwrap()[0].color >> 24, 0);
        for now in start..start + 3 {
            runtime.update(now, 1)?;
        }
        assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
        let stopped = runtime.host_mut().random.clone();
        runtime.dispatch_command(2, command(322))?;
        runtime.update(start + 3, 1)?;
        assert_random(&mut runtime, &stopped);
        assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
    }
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    runtime.destroy(1)?;
    assert!(runtime.drawables().get(1).is_none());
    Ok(())
}

#[test]
fn round_variants_register_grouped_faces_and_preserve_randomness_restart_and_release() -> Result<()>
{
    for (name, count, uv_first, uv_last) in [
        (b"roundy.ppi".as_slice(), 6, [0.2, 0.05], [0.8, 0.95]),
        (b"roundz.ppi".as_slice(), 7, [0., 0.], [1., 1.]),
    ] {
        let mut runtime = runtime_with_count(plugin(name), count)?;
        runtime.update(1, 1)?;
        let mut parameters = [0; 128];
        for (i, value) in [640f32, 1010., 1200.].into_iter().enumerate() {
            parameters[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        runtime.dispatch_command_with_buffers(
            2,
            command(325),
            &mut CommandBuffers {
                data1: Some(&mut parameters),
                ..Default::default()
            },
        )?;
        let view = Projection::default();
        for start in [2, 30] {
            let mut expected = runtime.host_mut().random.clone();
            for _ in 0..6 {
                expected.next_float();
            }
            runtime.dispatch_command(2, command(321))?;
            assert_random(&mut runtime, &expected);
            let drawable = runtime.drawables().get(1).unwrap();
            assert_eq!(drawable.blend_mode(), 0);
            let mesh = drawable.particle_mesh().unwrap();
            assert_eq!(mesh.projected_quad(0, &view).unwrap()[0].color >> 24, 0);
            assert_eq!(mesh.projected_quad(1, &view).unwrap()[0].uv, uv_first);
            assert_eq!(
                mesh.projected_quad(count as usize - 2, &view).unwrap()[3].uv,
                uv_last
            );
            assert_eq!(
                mesh.projected_quad(count as usize - 1, &view).unwrap()[0].color,
                u32::MAX
            );
            for now in start..start + 3 {
                runtime.update(now, 1)?;
            }
            assert_random(&mut runtime, &expected);
            let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
            assert_eq!(mesh.projected_quad(0, &view).unwrap()[0].color >> 24, 0);
            assert!(mesh.projected_quad(1, &view).unwrap()[0].color >> 24 > 0);
            assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
            runtime.dispatch_command(2, command(322))?;
            runtime.update(start + 3, 1)?;
            assert_random(&mut runtime, &expected);
            assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
        }
        runtime.dispatch_command(2, command(323))?;
        assert!(
            runtime
                .drawables()
                .get(1)
                .unwrap()
                .particle_mesh()
                .is_none()
        );
        runtime.destroy(1)?;
        assert!(runtime.drawables().get(1).is_none());
    }
    Ok(())
}

#[test]
fn explosion_restarts_with_shared_activation_and_preserves_task_controls() -> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"exprode.ppi"), 12)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (i, n) in [640f32, 300., 100., 50., 5., 20., 15.]
        .into_iter()
        .enumerate()
    {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&n.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    let view = Projection::default();
    for (start, last_alpha) in [(2, 0), (30, 51)] {
        runtime.dispatch_command(2, command(321))?;
        let drawable = runtime.drawables().get(1).unwrap();
        assert_eq!(drawable.blend_mode(), 0);
        assert!((0..12).all(|i| {
            drawable
                .particle_mesh()
                .unwrap()
                .projected_quad(i, &view)
                .unwrap()[0]
                .color
                >> 24
                == 0
        }));
        runtime.update(start, 1)?;
        runtime.update(start + 1, 1)?;
        let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
        assert_eq!(mesh.projected_quad(0, &view).unwrap()[0].color >> 24, 51);
        assert_eq!(
            mesh.projected_quad(11, &view).unwrap()[0].color >> 24,
            last_alpha
        );
        assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
        runtime.dispatch_command(2, command(322))?;
        let stopped = runtime.host_mut().random.clone();
        runtime.update(start + 2, 1)?;
        assert_random(&mut runtime, &stopped);
        assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
    }
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    runtime.destroy(1)?;
    assert!(runtime.drawables().get(1).is_none());
    Ok(())
}

#[test]
fn paper_shares_randomness_keeps_finite_particles_loaded_and_supports_task_controls() -> Result<()>
{
    let mut runtime = runtime_with_count(plugin(b"paper.ppi"), 3)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (i, n) in [1f32, 8., 65., 60., 1., 1., 0.].into_iter().enumerate() {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&n.to_le_bytes());
    }
    runtime.dispatch_command_with_buffers(
        2,
        command(325),
        &mut CommandBuffers {
            data1: Some(&mut parameters),
            ..Default::default()
        },
    )?;
    let view = Projection::default();
    let mut starts = Vec::new();
    for start in [2, 50] {
        let before = runtime.host_mut().random.clone();
        runtime.dispatch_command(2, command(321))?;
        let mut random = runtime.host_mut().random.clone();
        let mut before = before;
        assert_ne!(random.next_integer(), before.next_integer());
        assert_ne!(random.next_float(), before.next_float());
        let drawable = runtime.drawables().get(1).unwrap();
        assert_eq!(drawable.blend_mode(), 0);
        let quad = drawable
            .particle_mesh()
            .unwrap()
            .projected_quad(0, &view)
            .unwrap();
        assert_eq!(quad[0].color >> 24, 0);
        starts.push(quad[0].position);
        let mut visible = false;
        for now in start..start + 35 {
            runtime.update(now, 1)?;
            let quad = runtime
                .drawables()
                .get(1)
                .unwrap()
                .particle_mesh()
                .unwrap()
                .projected_quad(0, &view)
                .unwrap();
            visible |= quad[0].color >> 24 != 0;
        }
        assert!(visible);
        assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
        let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
        assert!((0..3).all(|i| {
            mesh.projected_quad(i, &view)
                .unwrap()
                .iter()
                .all(|v| v.color >> 24 == 0)
        }));
        runtime.dispatch_command(2, command(322))?;
        let stopped_random = runtime.host_mut().random.clone();
        runtime.update(start + 36, 1)?;
        assert_random(&mut runtime, &stopped_random);
        assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
    }
    assert_ne!(starts[0], starts[1]);
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    runtime.destroy(1)?;
    assert!(runtime.drawables().get(1).is_none());
    Ok(())
}

#[test]
fn rubble_registers_atlas_quads_retains_random_state_during_motion_and_restarts_cleanly()
-> Result<()> {
    let mut runtime = runtime_with_count(plugin(b"rubble.ppi"), 3)?;
    runtime.update(1, 1)?;
    let mut parameters = [0; 128];
    for (i, value) in [10f32, 20., 0., 100., 60., 20., 100., 8., 2.]
        .into_iter()
        .enumerate()
    {
        parameters[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    let view = Projection::default();
    for start in [2, 30] {
        runtime.dispatch_command_with_buffers(
            2,
            command(325),
            &mut CommandBuffers {
                data1: Some(&mut parameters),
                ..Default::default()
            },
        )?;
        let mut expected = runtime.host_mut().random.clone();
        for _ in 0..9 {
            expected.next_integer();
        }
        for _ in 0..18 {
            expected.next_float();
        }
        runtime.dispatch_command(2, command(321))?;
        assert_random(&mut runtime, &expected);
        let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
        for i in 0..3 {
            let quad = mesh.projected_quad(i, &view).unwrap();
            assert!(quad.iter().all(|v| v.color == 0x00ff_ffff));
            assert_eq!(quad[1].uv[0] - quad[0].uv[0], 0.5);
            assert_eq!(quad[2].uv[1] - quad[0].uv[1], 0.5);
        }
        for now in start..start + 10 {
            runtime.update(now, 1)?;
        }
        assert_random(&mut runtime, &expected);
        let mesh = runtime.drawables().get(1).unwrap().particle_mesh().unwrap();
        assert!((0..3).all(|i| mesh.projected_quad(i, &view).unwrap()[0].color == 0xffff_ffff));
        assert_eq!(runtime.dispatch_command(2, command(324))?, 1);
        runtime.dispatch_command(2, command(322))?;
        runtime.update(start + 10, 1)?;
        assert_eq!(runtime.drawables().get(1).unwrap().display(), 0);
        assert_random(&mut runtime, &expected);
    }
    runtime.dispatch_command(2, command(323))?;
    assert!(
        runtime
            .drawables()
            .get(1)
            .unwrap()
            .particle_mesh()
            .is_none()
    );
    runtime.destroy(1)?;
    assert!(runtime.drawables().get(1).is_none());
    Ok(())
}
