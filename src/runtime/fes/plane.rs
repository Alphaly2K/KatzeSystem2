use super::{ObjectState, Objects};
use crate::fes::ImageReference;
use crate::host::resources::ResourceServices;
use crate::runtime::{ObjectFactory, Runtime, Store, create_object, kind, route_with_buffers};
use crate::task::{Command, CommandBuffers};
use crate::{Error, Result};

impl<F: ObjectFactory> Runtime<F> {
    /// 显式推进一个 FES 对象的下层更新；调用方按 FES 顺序推进对象。
    pub fn update_fes_object(
        &mut self,
        owner: u32,
        objects: &mut Objects,
        handle: u32,
    ) -> Result<()> {
        self.store().update_fes_object(owner, objects, handle)
    }

    /// 按声明记录推进媒体，使用该记录的独立来源包装。
    pub fn update_fes_record(
        &mut self,
        owner: u32,
        objects: &mut Objects,
        index: usize,
    ) -> Result<()> {
        self.store().update_fes_record(owner, objects, index)
    }

    /// 移出 FES 子树并请求删除下层任务，任务释放仍发生在树更新中。
    pub fn remove_fes_object(
        &mut self,
        owner: u32,
        objects: &mut Objects,
        handle: u32,
    ) -> Result<()> {
        self.store().remove_fes_object(owner, objects, handle)
    }
}

impl<F: ObjectFactory> Store<'_, F> {
    /// 显式推进一个 FES 对象的下层更新；平面创建的任务直属 owner。
    /// 调用方按 FES 更新顺序调用，并将对象存储与 owner 保持同一生命周期。
    pub(in crate::runtime) fn update_fes_object(
        &mut self,
        owner: u32,
        objects: &mut Objects,
        handle: u32,
    ) -> Result<()> {
        self.update_fes_object_image(owner, objects, handle, None)
    }

    pub(super) fn update_fes_record(
        &mut self,
        owner: u32,
        objects: &mut Objects,
        index: usize,
    ) -> Result<()> {
        if self.tree.node(owner).is_none() {
            return Err(Error::new(0, "FES 所属任务不存在"));
        }
        self.prepare_fes_object(owner, objects, index)?;
        let record = &objects.update_order[index];
        let Some(handle) = objects.media_handle(record) else {
            return Ok(());
        };
        let image = record.image;
        self.update_fes_object_image(owner, objects, handle, image)?;
        if matches!(objects.get(handle).unwrap().state, ObjectState::DifImage(_)) {
            objects.update_order[index].image = objects.get(handle).unwrap().image;
        }
        Ok(())
    }

    pub(super) fn update_fes_object_image(
        &mut self,
        owner: u32,
        objects: &mut Objects,
        handle: u32,
        image: Option<u32>,
    ) -> Result<()> {
        let cache = objects.preloaded_images.clone();
        if self.tree.node(owner).is_none() {
            return Err(Error::new(0, "FES 所属任务不存在"));
        }
        self.restore_fes_draw_submission(owner, objects)?;
        objects.refresh_image_names(&self.host.languages)?;
        let object = objects
            .get(handle)
            .ok_or_else(|| Error::new(0, "FES 对象标识无效"))?;
        let canvas = matches!(object.state, ObjectState::Plane(_));
        if matches!(object.state, ObjectState::LogString(_)) {
            return self.update_fes_log(owner, objects, handle);
        }
        if matches!(object.state, ObjectState::String(_)) {
            return self.update_fes_string(owner, objects, handle);
        }
        if matches!(object.state, ObjectState::SavePanel(_)) {
            return self.update_fes_panel(owner, objects, handle, image);
        }
        if matches!(object.state, ObjectState::Draw(_)) {
            return self.update_fes_draw(owner, objects, handle);
        }
        if matches!(object.state, ObjectState::ScreenTransition(_)) {
            return self.update_fes_screen_transition(owner, objects, handle);
        }
        if matches!(object.state, ObjectState::CImage(_)) {
            return self.update_fes_cimage(owner, objects, handle, image);
        }
        if matches!(
            object.state,
            ObjectState::Image(_) | ObjectState::BackgroundTable(_)
        ) {
            return self.update_fes_image(owner, objects, handle, image);
        }
        if matches!(object.state, ObjectState::ImageWindow(_)) {
            return self.update_fes_image_window(owner, objects, handle, image);
        }
        if matches!(object.state, ObjectState::DifImage(_)) {
            return self.update_fes_difimage(owner, objects, handle);
        }
        if matches!(object.state, ObjectState::Button(_)) {
            return self.update_fes_button(owner, objects, handle, image);
        }
        if object.state.control().is_some() {
            return self.update_fes_control(owner, objects, handle);
        }
        if matches!(object.state, ObjectState::Viewport(_)) {
            return self.update_fes_viewport(objects, handle);
        }
        if matches!(object.state, ObjectState::Sound(_)) {
            return self.update_fes_sound(owner, objects, handle);
        }
        if matches!(object.state, ObjectState::Particle(_)) {
            return self.update_fes_particle(owner, objects, handle);
        }
        if matches!(object.state, ObjectState::ModelPlane(_)) {
            return self.update_fes_model_plane(owner, objects, handle);
        }
        let object = objects.get(handle).unwrap();
        if object.state.plane().is_none() {
            return match object.state {
                ObjectState::Base | ObjectState::CharacterTable(_) => Ok(()),
                _ => Err(Error::new(0, "FES 图像对象更新尚未接入共享绘制服务")),
            };
        }
        let creation_position = objects.plane_position(handle);
        let object = objects.get_mut(handle).unwrap();
        let state = object.state.plane_mut().unwrap();
        let mut task = object.task_id;
        self.check_fes_plane_binding(owner, task)?;
        if state.rebuild {
            if !canvas {
                if let Some(resource) = &state.size_resource {
                    state.size = self.fes_image_geometry(&cache, resource, true)?;
                }
            }
            if let Some(old) = task {
                self.fes_command(owner, Some(old), 3, [0; 3], None)?;
            }
            task = match create_object(self.reborrow(), owner, kind::PLANE, b"FE Plane", b"") {
                Ok(task) => Some(task),
                Err(error) => {
                    state.rebuild = false;
                    object.task_id = None;
                    return Err(error);
                }
            };
            object.task_id = task;
            self.fes_command(owner, task, 84, [0, state.creation_type, 0], None)?;
            if canvas {
                if let Some(resource) = &state.size_resource {
                    state.size = self.fes_image_geometry(&cache, resource, true)?;
                }
            }
            crate::host::diagnostics::trace_detail!(
                self.resources.diagnostic_trace.as_ref(),
                NativeDetail,
                "[fes-plane] handle={} size={:?} creation={} canvas={} resource={:?}",
                handle,
                state.size,
                state.creation_type,
                canvas,
                state.size_resource
            );
            let mut rectangle = [0; 32];
            for (i, value) in [
                0,
                0,
                0,
                (state.size[0] as f32).to_bits(),
                (state.size[1] as f32).to_bits(),
                if canvas { 4 } else { 32 },
                1,
                if canvas { u32::MAX } else { state.color },
            ]
            .into_iter()
            .enumerate()
            {
                rectangle[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
            }
            self.fes_command(
                owner,
                task,
                if canvas { 41 } else { 42 },
                [0; 3],
                Some(&mut rectangle),
            )?;
            if canvas {
                let mut bytes = creation_position[..3]
                    .iter()
                    .flat_map(|v| v.to_le_bytes())
                    .collect::<Vec<_>>();
                self.fes_command(owner, task, 51, [0, 0, 1], Some(&mut bytes))?;
            }
            if !state.dirty && state.blend_mode != 0 {
                self.fes_command(owner, task, 81, [0, state.blend_mode, 1], None)?;
            }
            state.rebuild = false;
        }
        self.update_fes_plane_properties(owner, objects, handle, task)
    }

    pub(super) fn update_fes_plane_properties(
        &mut self,
        owner: u32,
        objects: &mut Objects,
        handle: u32,
        task: Option<u32>,
    ) -> Result<()> {
        let cache = objects.preloaded_images.clone();
        let state = objects.get(handle).unwrap().state.plane().unwrap();
        let reference = state.viewport.clone();
        if let Some(viewport) = objects.lookup(&reference.name, reference.bank) {
            let target_object = objects.get(viewport).unwrap();
            let target = &target_object.state;
            let target_dirty = match target {
                ObjectState::Viewport(state) => state.dirty,
                ObjectState::Base | ObjectState::Draw(_) => target_object.base_dirty,
                ObjectState::Sound(state) => state.is_dirty(),
                ObjectState::Particle(state) => state.is_dirty(),
                _ => {
                    target.plane().is_some_and(|state| state.dirty)
                        || target.image().is_some_and(|state| state.updates.is_dirty())
                        || target.control().is_some_and(|state| state.updates.dirty)
                }
            };
            if state.viewport_dirty || target_dirty {
                let mut bytes = match target {
                    ObjectState::Viewport(state) => {
                        let [x, y] = state.position.map(integer_position);
                        Some(
                            [
                                x,
                                y,
                                x.wrapping_add(state.size[0]),
                                y.wrapping_add(state.size[1]),
                            ]
                            .map(i32::to_le_bytes)
                            .concat(),
                        )
                    }
                    _ => None,
                };
                objects
                    .get_mut(handle)
                    .unwrap()
                    .state
                    .plane_mut()
                    .unwrap()
                    .viewport_dirty = false;
                self.fes_command(owner, task, 89, [0, 0, 1], bytes.as_deref_mut())?;
            }
        }
        let state = objects.get_mut(handle).unwrap().state.plane_mut().unwrap();
        if !state.dirty {
            return Ok(());
        }
        if let Some(resource) = state.position_resource.take() {
            let offset = self.fes_image_geometry(&cache, &resource, false)?;
            let next = [offset[0] as f32, offset[1] as f32];
            if state.position[..2] != next {
                state.position[..2].copy_from_slice(&next);
                objects.invalidate(handle)?;
            }
        }
        let position = objects.plane_position(handle);
        let base = objects.plane_base_point(handle);
        let object = objects.get(handle).unwrap();
        let state = object.state.plane().unwrap();
        let mut vectors = vec![
            (51, 0, [position[0], position[1], position[2]]),
            (49, 0, [base[0], base[1], state.priority as f32]),
        ];
        let vram = match &object.state {
            ObjectState::Plane(plane) => Some(plane.vram()),
            ObjectState::String(text) => Some(text.layout.base.vram()),
            _ => None,
        };
        if let Some(vram) = vram {
            let offset = if matches!(object.state, ObjectState::String(_)) {
                [0; 2]
            } else {
                objects.canvas_offset
            };
            vectors.push((
                51,
                1,
                [
                    offset[0].wrapping_add(integer_position(vram[0])) as f32,
                    offset[1].wrapping_add(integer_position(vram[1])) as f32,
                    vram[2],
                ],
            ));
        }
        vectors.push((66, 0, state.scale()[..3].try_into().unwrap()));
        for (code, source, value) in vectors {
            let mut bytes = value.map(f32::to_le_bytes).concat();
            self.fes_command(owner, task, code, [source, 0, 1], Some(&mut bytes))?;
        }
        let mut matrix = state.matrix().map(f32::to_le_bytes).concat();
        self.fes_command(owner, task, 57, [0, 0, 1], Some(&mut matrix))?;
        for (code, data) in [
            (59, [1, state.color, 1]),
            (47, [0, state.display as u32, 1]),
        ] {
            self.fes_command(owner, task, code, data, None)?;
        }
        if !matches!(object.state, ObjectState::String(_)) {
            self.fes_command(owner, task, 81, [0, state.blend_mode, 1], None)?;
        }
        objects
            .get_mut(handle)
            .unwrap()
            .state
            .plane_mut()
            .unwrap()
            .dirty = false;
        Ok(())
    }

    /// 先标记下层任务删除，再移出 FES 子树；任务实际释放仍发生在树更新中。
    pub(in crate::runtime) fn remove_fes_object(
        &mut self,
        owner: u32,
        objects: &mut Objects,
        handle: u32,
    ) -> Result<()> {
        objects.require_motion_idle()?;
        if self.tree.node(owner).is_none() {
            return Err(Error::new(0, "FES 所属任务不存在"));
        }
        if handle == objects.top() {
            return Err(Error::new(0, "FES 根对象随整个对象存储释放"));
        }
        let mut pending = vec![handle];
        while let Some(id) = pending.pop() {
            let object = objects
                .get(id)
                .ok_or_else(|| Error::new(0, "FES 对象标识无效"))?;
            pending.extend(object.children());
            if matches!(object.state, ObjectState::Draw(_)) {
                self.check_fes_draw_binding(owner, object.task_id)?;
            } else if let ObjectState::ScreenTransition(state) = &object.state {
                self.check_fes_screen_transition_binding(owner, object.task_id, state)?;
            } else if matches!(object.state, ObjectState::Button(_)) {
                self.check_fes_button_binding(owner, object.task_id)?;
            } else if matches!(object.state, ObjectState::Particle(_)) {
                self.check_fes_particle_binding(owner, object.task_id)?;
            } else if let Some(protocol) = super::slider::ControlKind::of(&object.state) {
                self.check_fes_control_binding(owner, object.task_id, protocol)?;
            } else if let ObjectState::String(state) = &object.state {
                if object.task_id.is_some_and(|task| {
                    !self.tree.node(task).is_some_and(|node| {
                        node.parent == Some(owner) && node.kind == state.task_kind()
                    })
                }) {
                    return Err(Error::new(0, "FES 下层文字任务绑定失效"));
                }
            } else if let ObjectState::LogString(state) = &object.state {
                self.check_fes_log_binding(owner, state)?;
            } else {
                self.check_fes_plane_binding(owner, object.task_id)?;
            }
            let mut tasks = object.input_tasks.clone();
            if let Some(task) = object.task_id {
                if !tasks.contains(&task) {
                    tasks.push(task);
                }
            }
            for task in tasks {
                if self.tree.node(task).is_some() {
                    self.fes_command(owner, Some(task), 3, [0; 3], None)?;
                }
            }
            let list = objects
                .image_list
                .map(|_| self.check_fes_image_list(owner, objects))
                .transpose()?;
            self.release_fes_object_images(owner, objects, id, list)?;
        }
        objects.remove(handle)?;
        Ok(())
    }

    pub(super) fn release_fes_media(&mut self, owner: u32, objects: &mut Objects) -> Result<()> {
        let list = objects.image_list.filter(|&list| {
            self.tree
                .find_reachable(owner, list)
                .is_some_and(|node| node.kind == kind::IMAGE_LIST)
        });
        for id in objects.objects.keys().copied().collect::<Vec<_>>() {
            self.release_fes_object_images(owner, objects, id, list)?;
        }
        let cache = std::rc::Rc::make_mut(&mut objects.preloaded_images);
        while let Some((name, image)) = cache.first_key_value() {
            self.resources
                .raw
                .release_owned_image(owner, image.handle)?;
            let name = name.clone();
            cache.remove(&name);
        }
        Ok(())
    }

    fn release_fes_object_images(
        &mut self,
        owner: u32,
        objects: &mut Objects,
        id: u32,
        list: Option<u32>,
    ) -> Result<()> {
        if self.resources.model_players.remove(&id).is_some() {
            self.resources.compositor.drawables_mut().remove(id);
        }
        for image in objects.get(id).unwrap().images.clone() {
            if let Some(list) = list {
                let pixels = self.resources.images.pixel_handle(image)?;
                let mut slot = [0; 4];
                let found = route_with_buffers(
                    self.reborrow(),
                    owner,
                    Command {
                        target: list,
                        sender: owner,
                        code: if pixels == 0 { 308 } else { 307 },
                        data: [if pixels == 0 { image } else { pixels }, 0, 0],
                    },
                    &mut CommandBuffers {
                        data0: None,
                        data1: Some(&mut slot),
                        external: None,
                    },
                )?;
                if found != 0 {
                    self.fes_command(
                        owner,
                        Some(list),
                        287,
                        [u32::from_le_bytes(slot), 0, 0],
                        None,
                    )?;
                }
            }
            self.resources.images.release(image)?;
            let object = objects.get_mut(id).unwrap();
            object.images.retain(|&candidate| candidate != image);
            if object.image == Some(image) {
                object.image = None;
            }
            for record in &mut objects.update_order {
                if record.image == Some(image) {
                    record.image = None;
                    record.prepared = false;
                }
            }
        }
        if let Some(image) = objects.get(id).unwrap().reference_image {
            if let Some(list) = list {
                let slot = objects
                    .get(id)
                    .unwrap()
                    .state
                    .image()
                    .unwrap()
                    .parent_priority;
                if slot != -1 {
                    self.fes_command(owner, Some(list), 287, [slot as u32, 0, 0], None)?;
                }
            }
            self.resources.images.release_reference(image)?;
            objects.get_mut(id).unwrap().reference_image = None;
        }
        if let ObjectState::DifImage(state) = &objects.get(id).unwrap().state {
            let resource = state.resource;
            if let Some(list) = list {
                let slot = objects
                    .get(id)
                    .unwrap()
                    .state
                    .image()
                    .unwrap()
                    .parent_priority;
                if slot != -1 {
                    self.fes_command(owner, Some(list), 287, [slot as u32, 0, 0], None)?;
                }
            }
            if let Some(resource) = resource {
                self.resources.images.release_resource_reference(resource)?;
            }
            let object = objects.get_mut(id).unwrap();
            let ObjectState::DifImage(state) = &mut object.state else {
                unreachable!()
            };
            state.resource = None;
            object.image = None;
        }
        let raw = objects.get(id).unwrap().raw_image;
        self.resources.raw.release_owned_image(owner, raw)?;
        objects.get_mut(id).unwrap().raw_image = 0;
        Ok(())
    }

    fn check_fes_plane_binding(&self, owner: u32, task: Option<u32>) -> Result<()> {
        if task.is_some_and(|task| {
            !self
                .tree
                .node(task)
                .is_some_and(|node| node.parent == Some(owner) && node.kind == kind::PLANE)
        }) {
            return Err(Error::new(0, "FES 下层二维任务绑定失效"));
        }
        Ok(())
    }

    pub(super) fn fes_command(
        &mut self,
        owner: u32,
        task: Option<u32>,
        code: u32,
        data: [u32; 3],
        bytes: Option<&mut [u8]>,
    ) -> Result<()> {
        if let Some(task) = task {
            route_with_buffers(
                self.reborrow(),
                owner,
                Command {
                    target: task,
                    sender: owner,
                    code,
                    data,
                },
                &mut CommandBuffers {
                    data0: None,
                    data1: bytes,
                    external: None,
                },
            )?;
        }
        Ok(())
    }

    pub(super) fn fes_image_geometry(
        &mut self,
        cache: &super::preload::Cache,
        reference: &ImageReference,
        size: bool,
    ) -> Result<[i32; 2]> {
        if reference.name.is_empty() {
            return Ok([0; 2]);
        }
        let services = self
            .resources
            .services
            .as_mut()
            .ok_or_else(|| Error::new(0, "运行时未配置 FES 图像元数据服务"))?;
        let expanded = self.host.languages.expand_image(&reference.name)?;
        let mut services = super::preload::ImageServices::new(cache, services.as_mut());
        let name = services.resolve(b"image", &expanded)?;
        let Some(data) = services.read(&name, crate::resource::ResourceMode::LooseFirst)? else {
            crate::host::diagnostics::trace_detail!(
                self.resources.diagnostic_trace.as_ref(),
                NativeDetail,
                "[imgref] name={:?} frame={} resolved={:?} 读取失败",
                String::from_utf8_lossy(&reference.name),
                reference.frame,
                String::from_utf8_lossy(&name)
            );
            return Ok([0; 2]);
        };
        let metadata = crate::hg3::Metadata::parse(&data)?;
        let Some(info) = metadata.frame(reference.frame).and_then(|frame| frame.info) else {
            crate::host::diagnostics::trace_detail!(
                self.resources.diagnostic_trace.as_ref(),
                NativeDetail,
                "[imgref] name={:?} frame={} resolved={:?} 无帧",
                String::from_utf8_lossy(&reference.name),
                reference.frame,
                String::from_utf8_lossy(&name)
            );
            return Ok([0; 2]);
        };
        crate::host::diagnostics::trace_detail!(
            self.resources.diagnostic_trace.as_ref(),
            NativeDetail,
            "[imgref] name={:?} frame={} resolved={:?} size={:?} offset={:?}",
            String::from_utf8_lossy(&reference.name),
            reference.frame,
            String::from_utf8_lossy(&name),
            info.size,
            info.offset
        );
        Ok(if size {
            info.size.map(|v| v as i32)
        } else {
            info.offset
        })
    }
}

impl Objects {
    pub(super) fn plane_position(&self, handle: u32) -> [f32; 4] {
        let mut chain = Vec::new();
        let mut next = Some(handle);
        while let Some(handle) = next {
            let object = self.get(handle).unwrap();
            let Some(state) = object.state.plane() else {
                break;
            };
            chain.push(state.position);
            next = object.parent.filter(|&parent| {
                matches!(self.get(parent).unwrap().state, ObjectState::CPlane(_) | ObjectState::Plane(_))
                    || matches!(&self.get(parent).unwrap().state,
                        ObjectState::String(state) if state.layout.encoding() == crate::host::font::TextEncoding::Cp932)
            });
        }
        chain.into_iter().rev().fold([0.0; 4], |parent, local| {
            std::array::from_fn(|i| local[i] + parent[i])
        })
    }

    pub(super) fn plane_base_point(&self, handle: u32) -> [f32; 4] {
        let mut chain = Vec::new();
        let mut next = Some(handle);
        while let Some(handle) = next {
            let object = self.get(handle).unwrap();
            chain.push(object.state.plane().unwrap().base_point);
            next = object
                .parent
                .filter(|&parent| matches!(self.get(parent).unwrap().state, ObjectState::Plane(_)));
        }
        chain.into_iter().rev().fold([0.0; 4], |parent, local| {
            std::array::from_fn(|i| local[i] + parent[i])
        })
    }
}

pub(super) fn integer_position(value: f32) -> i32 {
    if (-2147483648.0..2147483648.0).contains(&value) {
        value as i32
    } else {
        i32::MIN
    }
}
