use super::{ObjectState, Objects};
use crate::{Error, Result, expression::State, fes};

enum Command {
    Display(i32),
    BlendMode(u32),
    Size([i32; 2]),
    KeyPosition(i32, [i32; 2]),
    CoordinateMode(i32),
    SetId(i32),
    GetId(i32),
    Enable(i32),
    Priority(i32),
    Position(fes::ImageReference),
    Attach(Option<fes::ObjectReference>),
    Frame(u32, i32),
    Plane(fes::ObjectReference),
    Lock(i32),
    Capture([u32; 2]),
    ModelBody(Option<Vec<u8>>),
    ModelEffects(u32),
    Filter(crate::graphics::ImageFilter),
}

impl Objects {
    /// 消费已支持的对象属性及运动状态命令；其他命令返回 false。
    /// 属性请求在后续对象更新时生效；缺失目标改为整行数值求值。
    pub fn dispatch_object_command(
        &mut self,
        interpreter: &mut fes::Interpreter,
        line: &fes::Line,
        state: &mut State,
    ) -> Result<bool> {
        self.dispatch_object_command_with_services(interpreter, line, state, None, |_| Ok(None))
    }

    pub(super) fn dispatch_object_command_with_services(
        &mut self,
        interpreter: &mut fes::Interpreter,
        line: &fes::Line,
        state: &mut State,
        random: Option<&mut crate::kcs::ScriptRandom>,
        load_table: impl FnMut(&[u8]) -> Result<Option<Vec<u8>>>,
    ) -> Result<bool> {
        let args = interpreter.parameters(&line.bytes, state)?;
        let Some(name) = args.get(1).map(Vec::as_slice) else {
            return Ok(false);
        };
        let reserved_model_command = matches!(
            name,
            b"m2eff"
                | b"m2att"
                | b"m2fspeed"
                | b"m2prmscale"
                | b"m2iner"
                | b"m2enable_blink"
                | b"m2enable_lip"
                | b"m2splay"
                | b"m2draw"
        );
        let supported = matches!(
            name,
            b"disp"
                | b"bmode"
                | b"size"
                | b"keypos"
                | b"coordmode"
                | b"setid"
                | b"getid"
                | b"enable"
                | b"pri"
                | b"pos2"
                | b"delay"
                | b"ismot"
                | b"pos"
                | b"page"
                | b"getpos"
                | b"getpos2"
                | b"getbase"
                | b"getoffset"
                | b"getfile"
                | b"max"
                | b"baseopt"
                | b"tone"
                | b"tonetbl"
                | b"gettonetbl"
                | b"exist"
                | b"getsize"
                | b"endpos"
                | b"drawarea"
                | b"lineinfo"
                | b"load"
                | b"attach"
                | b"settbl"
                | b"pl"
                | b"lock"
                | b"play"
                | b"channel"
                | b"stype"
                | b"refcap"
                | b"filter"
                | b"m2body"
                | b"m2enable_eff"
                | b"init"
                | b"param"
                | b"start"
                | b"sndtbl"
                | b"next"
                | b"rev"
                | b"repeat"
                | b"shuffle"
        );
        if !supported && !reserved_model_command {
            return Ok(false);
        }
        let mut target = interpreter.command_object_reference(&args[0], state)?;
        if self
            .fallback_missing_target(interpreter, &target, &line.bytes, state)
            .map_err(|error| Error::new(line.offset + error.offset, error.message))?
        {
            return Ok(true);
        }
        if reserved_model_command {
            return Ok(true);
        }
        if matches!(name, b"delay" | b"ismot") {
            return self.dispatch_motion_metadata(interpreter, line.offset, &args, &target, state);
        }
        if self.count(&target.name) == 1 {
            target.bank = 0;
        }
        if matches!(
            name,
            b"sndtbl" | b"setid" | b"getid" | b"next" | b"rev" | b"repeat" | b"shuffle"
        ) && self.dispatch_sound_table_command(
            interpreter,
            line.offset,
            &args,
            &target,
            state,
            random,
        )? {
            return Ok(true);
        }
        if matches!(name, b"max" | b"baseopt" | b"getfile")
            && self.dispatch_character_table_command(
                interpreter,
                line.offset,
                &args,
                &target,
                state,
            )?
        {
            return Ok(true);
        }
        if matches!(
            name,
            b"max" | b"exist" | b"load" | b"tonetbl" | b"gettonetbl"
        ) && self.dispatch_background_table_command(
            interpreter,
            line.offset,
            &args,
            &target,
            state,
            load_table,
        )? {
            return Ok(true);
        }
        if matches!(
            name,
            b"baseopt" | b"max" | b"exist" | b"tonetbl" | b"gettonetbl"
        ) {
            return Ok(false);
        }
        if name == b"tone" {
            let mut tone = [100; 3];
            for (channel, value) in tone.iter_mut().zip(args.iter().skip(2)) {
                if !value.is_empty() {
                    *channel = interpreter
                        .eval(value, state)
                        .map_err(|error| Error::new(line.offset + error.offset, error.message))?
                        as u32;
                }
            }
            let banks = if target.bank == -1 {
                0..i64::from(self.count(&target.name) as i32)
            } else {
                i64::from(target.bank)..i64::from(target.bank) + 1
            };
            for bank in banks {
                let Some(handle) = self.lookup(&target.name, bank as i32) else {
                    break;
                };
                let object = self.get_mut(handle).unwrap();
                match &mut object.state {
                    ObjectState::ModelPlane(model) => model.set_tone(tone),
                    ObjectState::Image(_)
                    | ObjectState::BackgroundTable(_)
                    | ObjectState::Button(_) => {
                        let image = object.state.image_source_mut().unwrap();
                        image.tone = tone;
                        image.base.updates.request_rebuild();
                    }
                    _ => (),
                }
            }
            return Ok(true);
        }
        if matches!(name, b"init" | b"param" | b"start") {
            return self.dispatch_particle_command(interpreter, line.offset, &args, &target, state);
        }
        if name == b"getsize" {
            return self.dispatch_size_query(interpreter, line.offset, &args, &target, state);
        }
        if matches!(
            name,
            b"getpos2"
                | b"getbase"
                | b"getoffset"
                | b"getfile"
                | b"endpos"
                | b"drawarea"
                | b"lineinfo"
        ) {
            return self.dispatch_query_command(interpreter, line.offset, &args, &target, state);
        }
        if matches!(name, b"play" | b"channel" | b"stype") {
            return self.dispatch_sound_value_command(
                interpreter,
                line.offset,
                &args,
                &target,
                state,
            );
        }
        if matches!(name, b"pos" | b"page" | b"getpos" | b"load") {
            return self.dispatch_control_value_command(
                interpreter,
                line.offset,
                &args,
                &target,
                state,
            );
        }
        if name == b"getid" && target.bank == -1 {
            return Ok(true);
        }
        let plane = if name == b"pl" {
            let Some(reference) = args
                .get(2)
                .filter(|reference| !reference.is_empty() && reference[0] != b'[')
            else {
                return Ok(true);
            };
            let reference = interpreter.object_reference(reference, state)?;
            if reference.name.len() >= 32 || reference.name.as_bytes().contains(&0) {
                return Err(Error::new(
                    line.offset,
                    "FES 平面引用名称超过存储上限或包含零字节",
                ));
            }
            Some(reference)
        } else {
            None
        };
        let control = if name == b"attach" {
            args.get(2)
                .filter(|arg| !arg.is_empty())
                .map(|arg| interpreter.object_reference(arg, state))
                .transpose()?
        } else {
            None
        };
        let mut number = |index: usize, default| {
            args.get(index).map_or(Ok(default), |bytes| {
                let result = if matches!(name, b"disp" | b"m2enable_eff") {
                    interpreter.eval_fallback(bytes, state)
                } else {
                    interpreter.eval(bytes, state)
                };
                result.map_err(|error| Error::new(line.offset + error.offset, error.message))
            })
        };
        let command = match name {
            b"disp" => Command::Display(i32::from(number(2, 1)? != 0)),
            b"bmode" => Command::BlendMode(number(2, 0)? as u32),
            b"refcap" => Command::Capture([number(2, 0)? as u32, number(3, 45000)? as u32]),
            b"m2enable_eff" => Command::ModelEffects(number(2, 1)? as u32),
            b"m2body" => Command::ModelBody(args.get(2).cloned()),
            b"filter" => Command::Filter(crate::graphics::ImageFilter::parse(
                args.get(2).map_or(b"", Vec::as_slice),
            )),
            b"size" => Command::Size([number(2, 0)?, number(3, 0)?]),
            b"keypos" => Command::KeyPosition(number(2, 0)?, [number(3, 0)?, number(4, 0)?]),
            b"coordmode" => Command::CoordinateMode(number(2, 0)?),
            b"setid" => Command::SetId(number(2, 0)?),
            b"lock" => Command::Lock(number(2, 0)?),
            b"getid" => Command::GetId(number(2, 0)?),
            b"enable" => Command::Enable(i32::from(number(2, 0)? != 0)),
            b"pri" if args.len() > 2 => Command::Priority(number(2, 0)?),
            b"attach" => Command::Attach(control),
            b"settbl" => Command::Frame(number(2, 0)? as u32, number(3, 0)?),
            b"pl" => Command::Plane(plane.unwrap()),
            b"pos2" if args.len() > 2 => {
                let frame = number(3, 0)?;
                let file = &args[2];
                let end = file.iter().position(|&b| b == 0).unwrap_or(file.len());
                let mut reference = file[..end].to_vec();
                reference.extend(format!(":{frame}").bytes());
                let reference = fes::ImageReference::parse(&reference);
                if reference.name.len() >= 128 {
                    return Err(Error::new(line.offset, "FES POS2 名称超过存储上限"));
                }
                Command::Position(reference)
            }
            _ => return Ok(true),
        };
        if let Command::GetId(index) = command {
            let handle = self.lookup(&target.name, target.bank).unwrap();
            let Some(image) = self.get(handle).unwrap().state.image_source() else {
                return Err(Error::new(
                    line.offset,
                    "FES getid 目标类型不支持可移植的编号查询",
                ));
            };
            if let Some(value) = state.shared.get_mut(index as usize) {
                *value = image.image_number;
            }
            return Ok(true);
        }
        let banks = if target.bank == -1 {
            0..i64::from(self.count(&target.name) as i32)
        } else {
            i64::from(target.bank)..i64::from(target.bank) + 1
        };
        for bank in banks {
            let Some(handle) = self.lookup(&target.name, bank as i32) else {
                if matches!(
                    command,
                    Command::Position(_) | Command::Enable(_) | Command::Lock(_)
                ) {
                    continue;
                }
                break;
            };
            if let Command::CoordinateMode(mode) = command {
                self.set_image_coordinate_mode(handle, mode)?;
                continue;
            }
            let source = match &command {
                Command::Attach(Some(reference)) => self
                    .lookup(&reference.name, reference.bank)
                    .and_then(|source| self.get(source))
                    .filter(|object| match &object.state {
                        ObjectState::CPlane(_) | ObjectState::Plane(_) => true,
                        ObjectState::String(state) => {
                            state.layout.encoding() == crate::host::font::TextEncoding::Cp932
                        }
                        _ => false,
                    })
                    .map(|object| object.task_id.unwrap_or(0)),
                Command::Attach(None) => Some(0),
                _ => None,
            };
            let object = self.get_mut(handle).unwrap();
            let mut dirty = false;
            match &command {
                Command::ModelEffects(mode) => {
                    if let ObjectState::ModelPlane(model) = &mut object.state {
                        model.set_effects_mode(*mode);
                    }
                }
                Command::ModelBody(options) => {
                    if let ObjectState::ModelPlane(model) = &mut object.state {
                        model.set_body_options(options.as_deref())?;
                    }
                }
                Command::Capture(range) => {
                    if let ObjectState::DifImage(state) = &mut object.state {
                        state.capture = Some(*range);
                    }
                }
                Command::Filter(filter) => {
                    if let Some(image) = object.state.image_mut() {
                        image.set_filter(*filter);
                    }
                }
                Command::Display(value) => {
                    if let Some(image) = object.state.image_mut() {
                        dirty = image.display != *value;
                        image.display = *value;
                    } else if let Some(plane) = object.state.plane_mut() {
                        dirty = plane.display != *value;
                        plane.display = *value;
                    } else if let Some(slider) = object.state.control_mut() {
                        slider.set_display(*value);
                        dirty = true;
                    }
                }
                Command::BlendMode(value) => {
                    let plane = match &mut object.state {
                        ObjectState::CPlane(state) => state.as_mut(),
                        ObjectState::Plane(state) => &mut state.base,
                        _ => return Ok(false),
                    };
                    if plane.blend_mode != *value {
                        plane.blend_mode = *value;
                        plane.dirty = true;
                    }
                }
                Command::Size(size) => {
                    if let Some(image) = object.state.image_mut() {
                        image.set_size(*size);
                    } else if let Some(plane) = object.state.plane_mut() {
                        plane.size = *size;
                        plane.rebuild = true;
                    } else {
                        break;
                    }
                }
                Command::KeyPosition(mode, position) => {
                    if let Some(image) = object.state.image_mut() {
                        image.set_key_position(*mode, *position);
                    }
                }
                Command::CoordinateMode(_) => unreachable!(),
                Command::SetId(value) => {
                    if let Some(image) = object.state.image_source_mut() {
                        image.apply(
                            &fes::ObjectAttributes {
                                image_number: Some(*value),
                                ..Default::default()
                            },
                            bank as u32,
                            |name| Ok(name.to_vec()),
                        )?;
                    }
                }
                Command::Lock(value) => self.lock_button_position(handle, *value),
                Command::Priority(value) => {
                    if let Some(image) = object.state.image_mut() {
                        image.set_priority(*value);
                    } else if let Some(plane) = object.state.plane_mut() {
                        plane.priority = *value;
                        dirty = true;
                    } else if let Some(slider) = object.state.control_mut() {
                        slider.set_priority(*value);
                    }
                }
                Command::Position(reference) => {
                    if let Some(image) = object.state.image_mut() {
                        image.position_resource = Some(reference.clone());
                        dirty = true;
                    }
                }
                Command::Enable(value) => {
                    if let ObjectState::Button(button) = &mut object.state {
                        button.image.base.updates.dirty |= button.enabled != *value;
                        button.enabled = *value;
                    } else if let Some(slider) = object.state.control_mut() {
                        slider.set_enabled(*value);
                    }
                }
                Command::Frame(index, frame) => {
                    if let Some(image) = object.state.image_source_mut() {
                        if let Some(slot) = image.frames.get_mut(*index as usize) {
                            *slot = *frame;
                            image.frame_table_enabled = true;
                            image.frame_mapping_changed = true;
                        }
                    } else if let Some(slider) = object.state.control_mut() {
                        slider.set_frame(*index, *frame as u32);
                    }
                }
                Command::GetId(_) => unreachable!(),
                Command::Attach(control) => {
                    if let ObjectState::Button(button) = &mut object.state {
                        button.set_control(control.as_ref())?;
                    } else if let ObjectState::Particle(particle) = &mut object.state {
                        if let Some(source) = source {
                            particle.attach(source);
                        }
                    }
                }
                Command::Plane(reference) => {
                    let Some(image) = object.state.image_mut() else {
                        break;
                    };
                    if image.plane != *reference {
                        image.plane.clone_from(reference);
                        dirty = true;
                    }
                }
            }
            if dirty {
                self.invalidate(handle)?;
            }
        }
        Ok(true)
    }

    pub(super) fn fallback_missing_target(
        &self,
        interpreter: &mut fes::Interpreter,
        target: &fes::ObjectReference,
        bytes: &[u8],
        state: &mut State,
    ) -> Result<bool> {
        if self
            .lookup(
                &target.name,
                if target.bank == -1 { 0 } else { target.bank },
            )
            .is_some()
        {
            return Ok(false);
        }
        interpreter.eval_fallback(bytes, state)?;
        Ok(true)
    }

    fn dispatch_control_value_command(
        &mut self,
        interpreter: &mut fes::Interpreter,
        offset: usize,
        args: &[Vec<u8>],
        target: &fes::ObjectReference,
        state: &mut State,
    ) -> Result<bool> {
        let name = args[1].as_slice();
        if name == b"getpos" && target.bank == -1 {
            return Ok(true);
        }
        let mut number = |index: usize, default, state: &mut State| {
            args.get(index).map_or(Ok(default), |bytes| {
                interpreter
                    .eval(bytes, state)
                    .map_err(|error| Error::new(offset + error.offset, error.message))
            })
        };
        let mut values = [0; 3];
        if name != b"load" {
            let default = if name == b"getpos" { -1 } else { 0 };
            for (i, value) in values.iter_mut().enumerate() {
                *value = number(i + 2, default, state)?;
            }
        }
        let banks = if target.bank == -1 {
            0..i64::from(self.count(&target.name) as i32)
        } else {
            i64::from(target.bank)..i64::from(target.bank) + 1
        };
        for bank in banks {
            let Some(handle) = self.lookup(&target.name, bank as i32) else {
                if name == b"load" {
                    break;
                }
                continue;
            };
            let image_number = if name == b"load" {
                number(3, 0, state)?
            } else {
                0
            };
            let object = &mut self.objects.get_mut(&handle).unwrap().state;
            if name == b"getpos" {
                let position = if let Some(image) = object.image() {
                    let [x, y] = image.position.map(super::plane::integer_position);
                    [x, y, 0]
                } else if let Some(plane) = object.plane() {
                    std::array::from_fn(|i| super::plane::integer_position(plane.position[i]))
                } else if let Some(control) = object.control() {
                    [control.position, 0, 0]
                } else {
                    continue;
                };
                for (index, value) in values.into_iter().zip(position) {
                    if let Some(slot) = state.shared.get_mut(index as usize) {
                        *slot = value;
                    }
                }
                continue;
            }
            if name == b"pos" && (object.image().is_some() || object.plane().is_some()) {
                return Err(Error::new(offset, "FES 图形 pos 需要场景运动资源服务"));
            }
            if name == b"load" {
                if let ObjectState::ModelPlane(plane) = object {
                    plane.select(args.get(2).map_or(b"", Vec::as_slice))?;
                    continue;
                }
                if let Some(image) = object.image_source_mut() {
                    image.apply(
                        &fes::ObjectAttributes {
                            file: Some(args.get(2).cloned().unwrap_or_default()),
                            image_number: Some(image_number),
                            ..Default::default()
                        },
                        bank as u32,
                        |name| self.languages.expand_image(name),
                    )?;
                    continue;
                }
                if let ObjectState::Sound(sound) = object {
                    // 通用 load 分派已经求值一次，声音分支按原顺序重新求值。
                    let load_mode = number(3, 0, state)?;
                    let duration = number(4, 60, state)?;
                    sound.request_load(
                        args.get(2).map_or(b"", Vec::as_slice),
                        [load_mode, duration],
                    )?;
                    continue;
                }
                if matches!(object, ObjectState::CImage(_)) {
                    continue;
                }
            }
            if name == b"page" {
                if let ObjectState::Scroll2(scroll) = object {
                    scroll.page = values[2];
                }
            }
            if let Some(slider) = object.control_mut() {
                match name {
                    b"pos" => slider.set_position(values[0], 0),
                    b"page" => slider.set_range([values[0], values[1]]),
                    b"load" => slider.set_file(args.get(2).map_or(b"", Vec::as_slice))?,
                    _ => unreachable!(),
                }
            } else if !matches!(object, ObjectState::Base | ObjectState::Viewport(_))
                && name != b"pos"
            {
                return Err(Error::new(offset, "FES 此对象类型的数值或装载命令尚未接入"));
            }
        }
        Ok(true)
    }

    fn dispatch_motion_metadata(
        &mut self,
        interpreter: &mut fes::Interpreter,
        offset: usize,
        args: &[Vec<u8>],
        target: &fes::ObjectReference,
        state: &mut State,
    ) -> Result<bool> {
        let delay = args[1] == b"delay";
        if !delay && args.len() < 3 {
            return Ok(true);
        }
        let value = args.get(2).map_or(Ok(0), |bytes| {
            interpreter
                .eval(bytes, state)
                .map_err(|error| Error::new(offset + error.offset, error.message))
        })?;
        let banks = if target.bank == -1 {
            0..i64::from(self.count(&target.name) as i32)
        } else {
            i64::from(target.bank)..i64::from(target.bank) + 1
        };
        let mut active = false;
        for bank in banks {
            let Some(handle) = self.lookup(&target.name, bank as i32) else {
                return Ok(true);
            };
            if delay {
                self.get_mut(handle).unwrap().motion_delay = value as u32;
            } else {
                active |= match &self.get(handle).unwrap().state {
                    ObjectState::Particle(particle) => particle.playing(),
                    _ => self.motion_active(handle)?,
                };
            }
        }
        if !delay {
            if let Some(slot) = state.shared.get_mut(value as usize) {
                *slot = i32::from(active);
            }
        }
        Ok(true)
    }
}
