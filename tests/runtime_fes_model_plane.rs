use katze_system2::{
    Error, Result,
    expression::State,
    fes::Program,
    graphics::{Drawable, Projection, RenderTarget, Transform},
    host::{
        graphics::{GraphicsBackend, Surface, TextureFilter, software::SoftwareBackend},
        model::{ModelFrame, ModelPlayer, ModelSelection, ModelServices, ModelSetting},
        resources::{ResourceMode, ResourceServices},
    },
    runtime::{BaseObject, ObjectFactory, Runtime, TaskObject, fes::Scene, kind},
};
use std::{cell::RefCell, rc::Rc, sync::Arc};

#[derive(Debug, PartialEq)]
enum Event {
    Open(Vec<u8>),
    ReadModel,
    StartAction(Vec<u8>),
    ActionActive,
    AdvanceAction,
    ClearActions,
    Options(Vec<u8>, bool),
    BodyOptions(Vec<u8>),
    EffectsMode(u32),
    Tone([u32; 3]),
    Frame(u32, u32, [f32; 2]),
    Drop,
}

struct Models {
    events: Rc<RefCell<Vec<Event>>>,
    apply_options: bool,
}

impl ModelServices for Models {
    fn open(&mut self, selection: &[u8]) -> Result<Option<Box<dyn ModelPlayer>>> {
        self.events
            .borrow_mut()
            .push(Event::Open(selection.to_vec()));
        Ok(Some(Box::new(Player {
            events: self.events.clone(),
            apply_options: self.apply_options,
        })))
    }

    fn open_with_resources(
        &mut self,
        selection: &[u8],
        resources: &mut dyn ResourceServices,
    ) -> Result<Option<Box<dyn ModelPlayer>>> {
        let selection_fields = ModelSelection::parse(selection).unwrap();
        assert_eq!(selection_fields.options, b"5");
        let source = selection_fields.open(resources)?.unwrap();
        let mut signature = [0; 4];
        source.psz.read_exact_at(0, &mut signature)?;
        assert_eq!(&signature, b"PSZ\0");
        assert_eq!(source.initial_motion.as_deref(), Some(b"stand".as_slice()));
        assert_eq!(source.expression_config, None);
        assert_eq!(source.body_config.as_deref(), Some(b"body.dif".as_slice()));
        self.events.borrow_mut().push(Event::ReadModel);
        self.open(selection)
    }
}

struct Resources;

impl ResourceServices for Resources {
    fn resolve(&mut self, category: &[u8], name: &[u8]) -> Result<Vec<u8>> {
        Ok([category, b"/", name].concat())
    }

    fn read(&mut self, name: &[u8], mode: ResourceMode) -> Result<Option<Vec<u8>>> {
        assert_eq!(mode, ResourceMode::LooseFirst);
        Ok(match name {
            b"m2config/model.pfl" => {
                Some(b"#charaname\n1\tactor\tactor.psz\n#motname\n1\t0\tstand\t\tbody.dif".to_vec())
            }
            b"m2psb/actor.psz" => Some(b"PSZ\0synthetic bytes".to_vec()),
            _ => None,
        })
    }
}

struct Player {
    events: Rc<RefCell<Vec<Event>>>,
    apply_options: bool,
}

impl ModelPlayer for Player {
    fn attribute(&mut self, index: u32) -> Result<Option<[i32; 3]>> {
        Ok((index == 7).then_some([-11, 22, 33]))
    }

    fn start_action(&mut self, name: &[u8]) -> Result<()> {
        self.events
            .borrow_mut()
            .push(Event::StartAction(name.to_vec()));
        Ok(())
    }

    fn action_active(&mut self) -> Result<bool> {
        self.events.borrow_mut().push(Event::ActionActive);
        Ok(true)
    }

    fn advance_action(&mut self) -> Result<()> {
        self.events.borrow_mut().push(Event::AdvanceAction);
        Ok(())
    }

    fn clear_actions(&mut self) -> Result<()> {
        self.events.borrow_mut().push(Event::ClearActions);
        Ok(())
    }

    fn set_selection_options(&mut self, options: &[u8], transition: bool) -> Result<bool> {
        self.events
            .borrow_mut()
            .push(Event::Options(options.to_vec(), transition));
        Ok(self.apply_options)
    }

    fn set_body_options(&mut self, options: &[u8]) -> Result<()> {
        self.events
            .borrow_mut()
            .push(Event::BodyOptions(options.to_vec()));
        Ok(())
    }

    fn set_effects_mode(&mut self, mode: u32) -> Result<()> {
        self.events.borrow_mut().push(Event::EffectsMode(mode));
        Ok(())
    }

    fn set_tone(&mut self, rgb: [u32; 3]) -> Result<bool> {
        self.events.borrow_mut().push(Event::Tone(rgb));
        Ok(false)
    }

    fn frame(
        &mut self,
        time: u32,
        task_tick: u32,
        position: [f32; 2],
    ) -> Result<Option<ModelFrame>> {
        self.events
            .borrow_mut()
            .push(Event::Frame(time, task_tick, position));
        Ok(Some(ModelFrame {
            pixels: Arc::new(Surface::from_bgra([8, 12], [16, 32, 64, 255].repeat(96))?),
            origin: [-2, -3],
        }))
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.events.borrow_mut().push(Event::Drop);
    }
}

struct NoTasks;

impl ObjectFactory for NoTasks {
    fn create(&mut self, _: u32, _: u32, _: &[u8]) -> Result<Box<dyn TaskObject>> {
        Err(Error::new(0, "合成场景不创建任务"))
    }
}

#[test]
fn model_plane_samples_a_visible_player_and_removes_it_with_the_object() {
    let source = b"#DEFINE
M2PLANE actor
#OBJECT PRI DISP POS
actor 5 0 20,40
#START
actor load model,1,0,5
wait 1
actor disp 1
wait 1
actor load MODEL,1,0,5
wait 1
actor disp 0
wait 100
";
    for (available, bound_resources) in [(false, false), (true, false), (true, true)] {
        let mut runtime = Runtime::new(
            0,
            kind::ROOT,
            Box::new(BaseObject::new()),
            State::new(0),
            NoTasks,
        );
        runtime.drawing_mut().target = Some(RenderTarget::new([64; 2]).unwrap());
        runtime.drawing_mut().enabled = true;
        runtime.set_frame_view(
            Projection::default(),
            *Transform::default().matrix(),
            TextureFilter::Point,
        );
        let events = Rc::new(RefCell::new(Vec::new()));
        if bound_resources {
            runtime.set_resources(Resources);
        }
        if available {
            runtime.set_model_services(Models {
                events: events.clone(),
                apply_options: false,
            });
        }
        let mut scene = Scene::new(
            Program::from_text(source).unwrap(),
            runtime.host().handle_allocator(),
        )
        .unwrap();
        for (tick, displayed) in [(1, false), (2, true), (3, true), (4, false)] {
            if tick == 3 {
                let id = scene.objects().lookup("actor", 0).unwrap();
                let mut code = vec![0x15, 3];
                code.extend((0x8000_0000u32 + 25 * 4).to_le_bytes());
                code.push(3);
                code.extend(2f32.to_le_bytes());
                code.extend([0x2d, 0x3b]);
                scene
                    .objects_mut()
                    .unwrap()
                    .start_motion(
                        id,
                        katze_system2::kcs::Program::from_code(&code, vec![], 64).unwrap(),
                        &[],
                        0,
                    )
                    .unwrap();
            }
            runtime.object_mut(0).unwrap().state().1.update(tick);
            runtime.host_mut().system_time_ms = tick * 20;
            assert!(runtime.update_fes_scene(0, &mut scene, tick).unwrap());
            let id = scene.objects().lookup("actor", 0).unwrap();
            let drawable = runtime.drawables().get(id);
            assert_eq!(
                drawable.is_some_and(|drawable| drawable.display() != 0),
                available && displayed
            );
            if available && displayed {
                let drawable = drawable.unwrap();
                assert_eq!(drawable.transform().base_point()[2], 5.0);
            }
            let frame = runtime
                .with_frame(|draw, canvas| SoftwareBackend.render(draw, canvas, [64; 2]))
                .unwrap();
            assert_eq!(
                frame.pixel(17, 40),
                Some(if available && tick == 3 {
                    0xff40_2010
                } else {
                    0
                })
            );
            assert_eq!(
                frame.pixel(20, 40),
                Some(if available && displayed {
                    0xff40_2010
                } else {
                    0
                })
            );
            if tick == 3 {
                scene
                    .objects_mut()
                    .unwrap()
                    .stop_motions(id, &mut Default::default(), 64)
                    .unwrap();
            }
        }
        let id = scene.objects().lookup("actor", 0).unwrap();
        runtime
            .remove_fes_object(0, scene.objects_mut().unwrap(), id)
            .unwrap();
        assert!(runtime.drawables().get(id).is_none());
        if available {
            let expected = [
                Event::Open(b"model,1,0,5".to_vec()),
                Event::Frame(40, 2, [20., 40.]),
                Event::Frame(60, 3, [20., 40.]),
                Event::Drop,
            ];
            let events = events.borrow();
            if bound_resources {
                assert_eq!(events[0], Event::ReadModel);
                assert_eq!(events[1..], expected);
            } else {
                assert_eq!(*events, expected);
            }
        } else {
            assert!(events.borrow().is_empty());
        }
    }
}

#[test]
fn resizing_a_model_frame_preserves_the_order_of_overlapping_planes() -> Result<()> {
    struct ResizingModel;

    impl ModelServices for ResizingModel {
        fn open(&mut self, _: &[u8]) -> Result<Option<Box<dyn ModelPlayer>>> {
            Ok(Some(Box::new(Self)))
        }
    }

    impl ModelPlayer for ResizingModel {
        fn frame(&mut self, time: u32, _task_tick: u32, _: [f32; 2]) -> Result<Option<ModelFrame>> {
            let (size, origin) = if time == 20 {
                (8, [-4; 2])
            } else {
                (4, [-2; 2])
            };
            let pixels = [0, 0, 255, 255].repeat((size * size) as usize);
            Ok(Some(ModelFrame {
                pixels: Arc::new(Surface::from_bgra([size; 2], pixels)?),
                origin,
            }))
        }
    }

    let mut runtime = Runtime::new(
        0,
        kind::ROOT,
        Box::new(BaseObject::new()),
        State::new(0),
        NoTasks,
    );
    runtime.set_model_services(ResizingModel);
    runtime.drawing_mut().target = Some(RenderTarget::new([32; 2])?);
    runtime.drawing_mut().enabled = true;
    let mut scene = Scene::new(
        Program::from_text(
            b"#DEFINE
M2PLANE actor
#OBJECT PRI DISP POS
actor 5 1 16,16
#START
actor load model
wait 100
",
        )?,
        runtime.host().handle_allocator(),
    )?;

    for tick in 1..=2 {
        let time = tick * 20;
        runtime.host_mut().system_time_ms = time;
        assert!(runtime.update_fes_scene(0, &mut scene, tick)?);
        if tick == 1 {
            let overlay = u32::MAX;
            let drawables = runtime.drawables_mut();
            drawables.insert(
                overlay,
                Drawable::rectangle([16., 16., 0.], [1.; 2], 0xff00_ff00),
            )?;
            drawables.set_base_point(overlay, [0., 0., 5.]);
            drawables.set_display(overlay, 1);
        }
        let mut output = RenderTarget::new([32; 2])?;
        runtime.render_frame(
            &mut output,
            &Projection::default(),
            *Transform::default().matrix(),
            TextureFilter::Point,
        )?;
        let outer_pixel = if tick == 1 { 0xffff_0000 } else { 0 };
        assert_eq!(output.pixel(13, 16), Some(outer_pixel));
        assert_eq!(output.pixel(15, 16), Some(0xffff_0000));
        assert_eq!(output.pixel(16, 16), Some(0xff00_ff00), "time {time}");
    }
    Ok(())
}

#[test]
fn model_options_can_keep_a_player_until_its_motion_selection_changes() {
    let source = b"#DEFINE
M2PLANE actor
#START
actor load model,1,0,5
wait 1
actor load MODEL,1,0,6,,9
actor m2body 1,,3
actor m2body ,2
wait 1
actor m2body GLOW,,
actor m2body glow,,
wait 1
actor m2body Glow,,
wait 1
actor m2body
wait 1
actor m2body $str76
wait 1
actor m2body $str76
wait 1
actor load MODEL,1,2,6,,9
wait 100
";
    for apply_options in [true, false] {
        let mut runtime = Runtime::new(
            0,
            kind::ROOT,
            Box::new(BaseObject::new()),
            State::new(0),
            NoTasks,
        );
        let events = Rc::new(RefCell::new(Vec::new()));
        runtime.set_model_services(Models {
            events: events.clone(),
            apply_options,
        });
        let mut scene = Scene::new(
            Program::from_text(source).unwrap(),
            runtime.host().handle_allocator(),
        )
        .unwrap();
        runtime.numbers_mut().strings.insert(76, b"$str77".to_vec());
        for tick in 1..=8 {
            assert!(runtime.update_fes_scene(0, &mut scene, tick).unwrap());
        }
        let mut expected = vec![
            Event::Open(b"model,1,0,5".to_vec()),
            Event::Options(b"6,,9".to_vec(), true),
        ];
        if !apply_options {
            expected.extend([Event::Open(b"MODEL,1,0,6,,9".to_vec()), Event::Drop]);
        }
        expected.extend([
            Event::BodyOptions(b",2".to_vec()),
            Event::BodyOptions(b"GLOW,,".to_vec()),
            Event::BodyOptions(b"GLOW,,".to_vec()),
            Event::BodyOptions(Vec::new()),
            Event::Open(b"MODEL,1,2,6,,9".to_vec()),
            Event::Drop,
        ]);
        assert_eq!(*events.borrow(), expected);
    }
}

#[test]
fn model_body_resend_uses_current_defaults_until_explicitly_overridden() {
    #[derive(Default)]
    struct BodyCalls {
        selections: usize,
        defaults: Vec<Vec<u8>>,
        applied: Vec<Vec<u8>>,
    }
    struct DefaultModels(Rc<RefCell<BodyCalls>>);
    impl ModelServices for DefaultModels {
        fn open(&mut self, selection: &[u8]) -> Result<Option<Box<dyn ModelPlayer>>> {
            self.0.borrow_mut().selections += 1;
            Ok(Some(Box::new(DefaultPlayer {
                defaults: ModelSelection::parse(selection).unwrap().options.to_vec(),
                calls: self.0.clone(),
            })))
        }
    }
    struct DefaultPlayer {
        defaults: Vec<u8>,
        calls: Rc<RefCell<BodyCalls>>,
    }
    impl ModelPlayer for DefaultPlayer {
        fn set_options(&mut self, options: &[u8]) -> Result<bool> {
            self.calls.borrow_mut().selections += 1;
            self.defaults = options.to_vec();
            Ok(true)
        }

        fn default_body_options(&mut self) -> Result<Vec<u8>> {
            let mut calls = self.calls.borrow_mut();
            calls.defaults.push(self.defaults.clone());
            if calls.defaults.len() == 1 {
                return Err(katze_system2::Error::new(0, "Model defaults unavailable"));
            }
            Ok(self.defaults.clone())
        }

        fn set_body_options(&mut self, options: &[u8]) -> Result<()> {
            self.calls.borrow_mut().applied.push(options.to_vec());
            Ok(())
        }

        fn frame(&mut self, _: u32, _: u32, _: [f32; 2]) -> Result<Option<ModelFrame>> {
            Ok(None)
        }
    }

    let source = b"#DEFINE
M2PLANE actor
#START
actor load model,1,0,first
wait 2
actor m2body FIRST
actor load model,1,0,second
actor m2body
wait 1
actor m2body custom
wait 1
actor load model,1,2,replacement
actor m2body
wait 1
actor m2body $str76
wait 1
actor load model,1,3,next
actor m2body
wait 100
";
    let mut runtime = Runtime::new(
        0,
        kind::ROOT,
        Box::new(BaseObject::new()),
        State::new(0),
        NoTasks,
    );
    let calls = Rc::new(RefCell::new(BodyCalls::default()));
    runtime.set_model_services(DefaultModels(calls.clone()));
    runtime.numbers_mut().strings.insert(76, b"$str77".to_vec());
    let mut scene = Scene::new(
        Program::from_text(source).unwrap(),
        runtime.host().handle_allocator(),
    )
    .unwrap();
    let error = runtime.update_fes_scene(0, &mut scene, 1).unwrap_err();
    assert_eq!(error.message, "Model defaults unavailable");
    for tick in 1..=7 {
        assert!(runtime.update_fes_scene(0, &mut scene, tick).unwrap());
    }
    let calls = calls.borrow();
    assert_eq!(calls.selections, 4);
    assert_eq!(calls.defaults, [b"first".as_slice(), b"first", b"second"]);
    assert_eq!(
        calls.applied,
        [
            b"second".to_vec(),
            b"custom".to_vec(),
            b"custom".to_vec(),
            Vec::new(),
            Vec::new()
        ]
    );
}

#[test]
fn model_effects_mode_uses_the_raw_value_and_survives_player_replacement() {
    let source = b"#DEFINE
M2PLANE actor
#START
actor load model,1,0
wait 1
actor m2enable_eff 0
actor m2enable_eff -1
wait 1
actor m2enable_eff -1
wait 1
actor load model,1,2
wait 1
actor m2enable_eff
wait 1
actor m2enable_eff
wait 100
";
    let mut runtime = Runtime::new(
        0,
        kind::ROOT,
        Box::new(BaseObject::new()),
        State::new(0),
        NoTasks,
    );
    let events = Rc::new(RefCell::new(Vec::new()));
    runtime.set_model_services(Models {
        events: events.clone(),
        apply_options: true,
    });
    let mut scene = Scene::new(
        Program::from_text(source).unwrap(),
        runtime.host().handle_allocator(),
    )
    .unwrap();
    for tick in 1..=6 {
        assert!(runtime.update_fes_scene(0, &mut scene, tick).unwrap());
    }
    assert_eq!(
        *events.borrow(),
        [
            Event::Open(b"model,1,0".to_vec()),
            Event::EffectsMode(u32::MAX),
            Event::Open(b"model,1,2".to_vec()),
            Event::Drop,
            Event::EffectsMode(u32::MAX),
            Event::EffectsMode(1),
        ]
    );
}

fn table_record(key: i32, children: &[Vec<u8>], choice: Option<(&[u8], &[u8])>) -> Vec<u8> {
    let payload_len = if choice.is_some() { 100 } else { 4 };
    let mut record = vec![0; 12 + payload_len];
    if !children.is_empty() {
        record[4..8].copy_from_slice(&((12 + payload_len) as u32).to_le_bytes());
    }
    record[8..12].copy_from_slice(&(payload_len as u32).to_le_bytes());
    record[12..16].copy_from_slice(&key.to_le_bytes());
    if let Some((profile, options)) = choice {
        record[48..48 + profile.len()].copy_from_slice(profile);
        record[80..80 + options.len()].copy_from_slice(options);
    }
    for (index, child) in children.iter().enumerate() {
        let start = record.len();
        record.extend_from_slice(child);
        if index + 1 < children.len() {
            record[start..start + 4].copy_from_slice(&(child.len() as u32).to_le_bytes());
        }
    }
    record
}

struct TableResources(Vec<u8>);

impl ResourceServices for TableResources {
    fn resolve(&mut self, category: &[u8], name: &[u8]) -> Result<Vec<u8>> {
        Resources.resolve(category, name)
    }

    fn read(&mut self, name: &[u8], mode: ResourceMode) -> Result<Option<Vec<u8>>> {
        if name == b"config.int/fixture.set" {
            assert_eq!(mode, ResourceMode::LooseFirst);
            return Ok(Some(self.0.clone()));
        }
        Resources.read(name, mode)
    }
}

#[test]
fn character_table_drives_model_resource_loading_and_clears_failed_selections() {
    let shape = table_record(0, &[table_record(7, &[], Some((b"@", b"1@4")))], None);
    let expression = table_record(1, &[table_record(9, &[], Some((b"model", b"@@5")))], None);
    let body = table_record(3, &[expression, shape], None);
    let table = table_record(5, &[body], None);
    let source = b"#DEFINE
CHTABLE2 table
M2PLANE actor
#OBJECT TABLE
table config.int/fixture.set
#OBJECT PRI DISP POS
actor 5 1 20,40
#START
table max 10
table max 11 5
table max 12 5 3
table max 13 5 3 0
table max 14 99
table baseopt s
table getfile 601 5 3 7 9
table baseopt
table getfile 600 5 3 7 9
actor tone ($0+=50) ($1+=200) ($2+=25) ($3+=1)
actor load $str600;
strvar 602 old
table getfile 602 99 3 7 9
wait 1
actor tone
wait 100
";
    for prepare in [false, true] {
        let mut runtime = Runtime::new(
            0,
            kind::ROOT,
            Box::new(BaseObject::new()),
            State::new(16),
            NoTasks,
        );
        runtime.drawing_mut().target = Some(RenderTarget::new([64; 2]).unwrap());
        runtime.drawing_mut().enabled = true;
        runtime.set_frame_view(
            Projection::default(),
            *Transform::default().matrix(),
            TextureFilter::Point,
        );
        runtime.set_resources(TableResources(table.clone()));
        let events = Rc::new(RefCell::new(Vec::new()));
        runtime.set_model_services(Models {
            events: events.clone(),
            apply_options: false,
        });
        let mut scene = Scene::new(
            Program::from_text(source).unwrap(),
            runtime.host().handle_allocator(),
        )
        .unwrap();
        if prepare {
            assert!(runtime.prepare_fes_scene(0, &mut scene).unwrap());
        }
        assert!(runtime.update_fes_scene(0, &mut scene, 1).unwrap());
        let numbers = runtime.numbers();
        assert_eq!(&numbers.shared[..4], &[50, 200, 25, 0]);
        assert_eq!(&numbers.shared[10..15], &[1, 1, 2, 1, 0]);
        assert_eq!(numbers.strings[&600], b"model,1,0,5");
        assert_eq!(numbers.strings[&601], b"models,1,0,5");
        assert!(numbers.strings[&602].is_empty());
        for (tick, color) in [(1, 0xff20_4004), (2, 0xff40_2010)] {
            if tick > 1 {
                assert!(runtime.update_fes_scene(0, &mut scene, tick).unwrap());
            }
            let frame = runtime
                .with_frame(|draw, canvas| SoftwareBackend.render(draw, canvas, [64; 2]))
                .unwrap();
            assert_eq!(frame.pixel(20, 40), Some(color));
        }
        let events = events.borrow();
        assert_eq!(events[0], Event::ReadModel);
        assert_eq!(events[1], Event::Open(b"model,1,0,5".to_vec()));
        assert_eq!(events[2], Event::Tone([50, 200, 25]));
        assert_eq!(events[4], Event::Tone([100; 3]));
        assert!(events.iter().any(|event| matches!(event, Event::Frame(..))));
    }
}

#[test]
fn reserved_fes_model_commands_continue_without_applying_arguments() -> Result<()> {
    let actions = b"#DEFINE
M2PLANE actor[2]
#OBJECT DISP
actor 0
#START
actor[0] load first
actor[1] load second
actor m2eff ($0+=1)
actor[0] m2att ($0+=1)
actor m2fspeed ($0+=1)
actor[1] m2prmscale ($0+=1)
actor m2iner ($0+=1)
actor[($1+=1)-1] m2enable_blink ($0+=1)
actor m2enable_lip ($0+=1)
actor[1] m2splay ($0+=1)
actor m2draw ($0+=1)
$2=7
wait 100
";
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut runtime = Runtime::new(
        0,
        kind::ROOT,
        Box::new(BaseObject::new()),
        State::new(3),
        NoTasks,
    );
    runtime.set_model_services(Models {
        events: events.clone(),
        apply_options: true,
    });
    let mut scene = Scene::new(
        Program::from_text(actions)?,
        runtime.host().handle_allocator(),
    )?;

    assert!(runtime.update_fes_scene(0, &mut scene, 1)?);
    assert_eq!(runtime.numbers().shared.as_slice(), &[0, 1, 7]);
    assert_eq!(
        *events.borrow(),
        [
            Event::Open(b"first".to_vec()),
            Event::Open(b"second".to_vec())
        ],
    );
    Ok(())
}

#[test]
fn model_effect_wait_uses_media_status_even_for_hidden_planes() {
    struct TimedModels;
    impl ModelServices for TimedModels {
        fn open(&mut self, selection: &[u8]) -> Result<Option<Box<dyn ModelPlayer>>> {
            let until = match selection {
                b"first" => 20,
                b"second" => 50,
                _ => unreachable!(),
            };
            Ok(Some(Box::new(TimedPlayer(until))))
        }
    }
    struct TimedPlayer(u32);
    impl ModelPlayer for TimedPlayer {
        fn effects_active(&mut self, now: u32) -> Result<bool> {
            Ok(now < self.0)
        }

        fn frame(&mut self, _: u32, _: u32, _: [f32; 2]) -> Result<Option<ModelFrame>> {
            panic!("Hidden planes only query effect status");
        }
    }

    let source = b"#DEFINE
M2PLANE actor[2]
#OBJECT DISP
actor 0
#START
actor[0] load first
actor[1] load second
m2_waiteff
m2_waiteff actor[($0+=1)-1]
$1=1
m2_waiteff actor
$2=1
m2_waiteff absent
$3=1
wait 100
";
    let mut runtime = Runtime::new(
        0,
        kind::ROOT,
        Box::new(BaseObject::new()),
        State::new(4),
        NoTasks,
    );
    runtime.set_model_services(TimedModels);
    let mut scene = Scene::new(
        Program::from_text(source).unwrap(),
        runtime.host().handle_allocator(),
    )
    .unwrap();

    for (tick, expected) in [
        (1, [1, 0, 0, 0]),
        (2, [1, 0, 0, 0]),
        (3, [1, 1, 0, 0]),
        (4, [1, 1, 0, 0]),
        (5, [1, 1, 0, 0]),
        (6, [1, 1, 1, 0]),
        (7, [1, 1, 1, 1]),
    ] {
        runtime.host_mut().system_time_ms = tick * 10;
        assert!(runtime.update_fes_scene(0, &mut scene, tick).unwrap());
        assert_eq!(
            runtime.numbers().shared.as_slice(),
            &expected,
            "tick {tick}"
        );
    }
}

#[test]
fn model_configuration_routes_queries_and_resets_to_the_session_host() -> Result<()> {
    #[derive(Debug, PartialEq, Eq)]
    enum Control {
        Get(ModelSetting, Vec<u8>),
        Set(ModelSetting, Vec<u8>, i32),
        Reset,
        ResetView([u32; 2]),
    }
    struct Controls(Rc<RefCell<Vec<Control>>>);
    impl ModelServices for Controls {
        fn get_setting(&mut self, setting: ModelSetting, group: &[u8]) -> Result<Option<i32>> {
            self.0
                .borrow_mut()
                .push(Control::Get(setting, group.to_vec()));
            Ok((setting == ModelSetting::InertiaLevel).then_some(-37))
        }
        fn set_setting(&mut self, setting: ModelSetting, group: &[u8], value: i32) -> Result<()> {
            self.0
                .borrow_mut()
                .push(Control::Set(setting, group.to_vec(), value));
            Ok(())
        }
        fn reset_settings(&mut self) -> Result<()> {
            self.0.borrow_mut().push(Control::Reset);
            Ok(())
        }
        fn reset_view(&mut self, size: [u32; 2]) -> Result<()> {
            self.0.borrow_mut().push(Control::ResetView(size));
            Ok(())
        }
    }
    let program = Program::from_text(
        br#"#START
$0=81
$1=82
\0=17
\1=19
m2_getconf iner_lv 0 hair
m2_getconf motion 1
m2_getconf iner_lv 512 hair
m2_getconf iner_lv 2
m2_getconf unknown ($2+=1)
m2_setconf motion
m2_setconf fade
m2_setconf interleave
m2_setconf iner_lv (($2+=1)*-30) coat
m2_setconf iner_enable 1
m2_setconf reset
m2_resetview
$3=\0
$4=\1
wait 10
"#,
    )?;
    for enabled in [false, true] {
        let mut runtime = Runtime::new(
            0,
            kind::ROOT,
            Box::new(BaseObject::new()),
            State::new(513),
            NoTasks,
        );
        let calls = Rc::new(RefCell::new(Vec::new()));
        runtime.host_mut().surface_size = [64, 48];
        if enabled {
            runtime.set_model_services(Controls(calls.clone()));
        }
        let mut scene = Scene::new(program.clone(), runtime.host().handle_allocator())?;
        assert!(runtime.update_fes_scene(0, &mut scene, 1)?);
        let values = &runtime.numbers().shared;
        assert_eq!(&values[..2], [81, 82]);
        assert_eq!(values[4], 19);
        assert_eq!(values[512], 0);
        if enabled {
            assert_eq!(&values[2..4], [1, -37]);
            assert_eq!(
                *calls.borrow(),
                [
                    Control::Get(ModelSetting::InertiaLevel, b"hair".to_vec()),
                    Control::Get(ModelSetting::Motion, Vec::new()),
                    Control::Get(ModelSetting::InertiaLevel, b"hair".to_vec()),
                    Control::Set(ModelSetting::Motion, Vec::new(), 1),
                    Control::Set(ModelSetting::Fade, Vec::new(), 1),
                    Control::Set(ModelSetting::Interleave, Vec::new(), 0),
                    Control::Set(ModelSetting::InertiaLevel, b"coat".to_vec(), -30),
                    Control::Reset,
                    Control::ResetView([64, 48]),
                ]
            );
        } else {
            assert_eq!(&values[2..4], [0, 17]);
            assert!(calls.borrow().is_empty());
        }
    }
    Ok(())
}

#[test]
fn ordinary_model_plane_opens_through_kcs_draws_and_releases() -> Result<()> {
    use katze_system2::{
        graphics::GraphicsFactory,
        kcs::Program as Kcs,
        runtime::{KcsFactory, ProgramLoader},
        task::Command,
    };
    struct Entry(Kcs);
    impl ProgramLoader for Entry {
        fn load(&mut self, _: &[u8]) -> Result<Option<Kcs>> {
            Ok(Some(self.0.clone()))
        }
    }

    struct OrdinaryModels(Models);
    impl ModelServices for OrdinaryModels {
        fn open_for_plane(
            &mut self,
            selection: &[u8],
            transition: bool,
            resources: Option<&mut dyn ResourceServices>,
        ) -> Result<Option<Box<dyn ModelPlayer>>> {
            assert!(!transition);
            self.0.open_with_resources(selection, resources.unwrap())
        }
    }

    let mut code = Vec::new();
    let mut instruction = |op, operands: &[(u8, u32)]| {
        code.push(op);
        for &(flags, value) in operands {
            code.push(flags);
            code.extend(value.to_le_bytes());
        }
    };
    instruction(0x2b, &[(3, 925), (3, 0)]);
    instruction(0x26, &[(3, 40)]);
    instruction(0x25, &[(3, kind::MODEL_PLANE)]);
    instruction(0x25, &[(3, 0)]);
    instruction(0x25, &[(3, 64)]);
    instruction(0x2b, &[(3, 66), (3, 12)]);
    instruction(0x26, &[(3, 0)]);
    instruction(0x25, &[(0x13, 0)]);
    instruction(0x25, &[(3, 80)]);
    instruction(0x25, &[(3, 0)]);
    instruction(0x2b, &[(3, 906), (3, 12)]);
    instruction(0x25, &[(0x13, 0)]);
    instruction(0x2b, &[(3, 909), (3, 4)]);
    instruction(0x26, &[(3, 4)]);
    instruction(0x25, &[(0x13, 0)]);
    instruction(0x25, &[(3, 96)]);
    instruction(0x2b, &[(3, 1027), (3, 8)]);
    instruction(0x26, &[(3, 8)]);
    instruction(0x25, &[(0x13, 0)]);
    instruction(0x2b, &[(3, 1028), (3, 4)]);
    instruction(0x26, &[(3, 12)]);
    for (index, at) in [(7, 16), (8, 28)] {
        instruction(0x25, &[(0x13, 0)]);
        for word in [index, at, at + 4, at + 8] {
            instruction(0x25, &[(3, word)]);
        }
        instruction(0x2b, &[(3, 910), (3, 20)]);
    }
    instruction(0x25, &[(0x13, 0)]);
    for channel in [200, 25, 0] {
        instruction(0x25, &[(3, channel)]);
    }
    instruction(0x2b, &[(3, 919), (3, 16)]);
    instruction(0x25, &[(0x13, 0)]);
    instruction(0x25, &[(3, 1)]);
    instruction(0x2b, &[(3, 918), (3, 8)]);
    for action in [1047, 1048] {
        instruction(0x25, &[(0x13, 0)]);
        instruction(0x2b, &[(3, action), (3, 4)]);
    }
    instruction(0x3b, &[]);
    let mut memory = vec![0; 128];
    memory[64..69].copy_from_slice(b"model");
    memory[80..91].copy_from_slice(b"model,1,0,5");
    memory[96..101].copy_from_slice(b"greet");
    let program = Kcs::from_code(&code, memory, 128)?;

    let events = Rc::new(RefCell::new(Vec::new()));
    let mut runtime = Runtime::new(
        0,
        kind::ROOT,
        Box::new(BaseObject::new()),
        State::new(0),
        GraphicsFactory {
            fallback: KcsFactory::new(Entry(program)),
        },
    );
    runtime.set_model_services(OrdinaryModels(Models {
        events: events.clone(),
        apply_options: true,
    }));
    runtime.set_resources(Resources);
    let entry = runtime.create(0, kind::ORDINARY, b"entry", b"")?;
    runtime.update(1, 1)?;
    let vm = runtime.object(entry).unwrap().interpreter().unwrap();
    let id = u32::from_le_bytes(vm.read(0, 4)?.try_into().unwrap());
    assert_eq!(runtime.tree().node(id).unwrap().kind, kind::MODEL_PLANE);
    assert_eq!(vm.read(4, 8)?, &[0; 8]);
    assert_eq!(vm.read(12, 4)?, &1u32.to_le_bytes());
    assert_eq!(
        vm.read(16, 12)?,
        [-11i32, 22, 33].map(i32::to_le_bytes).as_flattened()
    );
    assert_eq!(vm.read(28, 12)?, &[0; 12]);
    assert_eq!(vm.read(40, 4)?, &1u32.to_le_bytes());
    assert_eq!(
        &events.borrow()[..6],
        &[
            Event::ReadModel,
            Event::Open(b"model,1,0,5".to_vec()),
            Event::StartAction(b"greet".to_vec()),
            Event::ActionActive,
            Event::AdvanceAction,
            Event::ClearActions
        ]
    );
    runtime.drawables_mut().set_position(id, [10., 20., 0.]);
    runtime.drawables_mut().set_color(id, 0xff40_c864, 1);
    runtime.host_mut().system_time_ms = 23;
    runtime.update(2, 1)?;
    let drawable = runtime.drawables().get(id).unwrap();
    assert_eq!(drawable.bounds(), [[-2., -3., 0.], [6., 9., 0.]]);
    assert_eq!(drawable.transform().position(), [10., 20., 0.]);
    assert!(events.borrow().contains(&Event::Frame(23, 2, [10., 20.])));
    assert_eq!(
        drawable
            .transformed_triangle(0, *Transform::default().matrix())
            .unwrap()[0]
            .color,
        0xff80_3100,
    );
    runtime.drawing_mut().target = Some(RenderTarget::new([64; 2])?);
    runtime.drawing_mut().enabled = true;
    let mut output = RenderTarget::new([64; 2])?;
    assert!(runtime.render_frame(
        &mut output,
        &Projection::default(),
        *Transform::default().matrix(),
        TextureFilter::Point,
    )?);
    assert_eq!(output.pixel(8, 17), Some(0xff13_0700));
    runtime.dispatch_command(
        0,
        Command {
            target: id,
            sender: 0,
            code: 544,
            data: [0, 0, 0],
        },
    )?;
    runtime.update(3, 1)?;
    runtime.render_frame(
        &mut output,
        &Projection::default(),
        *Transform::default().matrix(),
        TextureFilter::Point,
    )?;
    assert_eq!(output.pixel(8, 17), Some(0xff20_0600));

    runtime.dispatch_command(
        0,
        Command {
            target: id,
            sender: 0,
            code: 3,
            data: [0; 3],
        },
    )?;
    runtime.update(4, 1)?;
    assert!(runtime.drawables().get(id).is_none());
    assert_eq!(events.borrow().last(), Some(&Event::Drop));
    Ok(())
}
