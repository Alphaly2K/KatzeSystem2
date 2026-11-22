use super::{ObjectFactory, ObjectHost};
use crate::{
    Error, Result,
    graphics::model_plane::{
        ACTION_ACTIVE, ADVANCE_ACTION, ATTRIBUTE, BIND_VOICE, BUSY, CLEAR_ACTIONS, CLEAR_EFFECTS,
        GET_DIFFERENCES, LOAD, RESET_INERTIA_GROUPS, SCALE_DIFFERENCE_SPEED,
        SCALE_DIFFERENCE_VALUE, SET_BLINK_MODE, SET_DIFFERENCES, SET_EFFECTS_MODE, SET_FILTER,
        SET_INERTIA_GROUP, SET_LIP_MODE, SET_TONE, SET_WAITING_MOTION, START_ACTION, START_FADE,
        STOP_WAITING_MOTION,
    },
    host::model::MAX_CURRENT_DIFFERENCES_BYTES,
    kcs::{Host, Interpreter, NativeReturn, format_string},
    read,
    runtime::kind,
    task::CommandBuffers,
};

impl<F: ObjectFactory> ObjectHost<'_, F> {
    pub(super) fn model_plane_native(
        &mut self,
        index: u32,
        arguments: &[u8],
        vm: &mut Interpreter,
    ) -> Result<NativeReturn> {
        if index == 925 {
            return Ok(NativeReturn::Value(u32::from(
                self.model_services_available(),
            )));
        }
        if index == 932 {
            if !arguments.is_empty() {
                return Err(Error::new(vm.pc, "KCS native 参数字节数不匹配"));
            }
            if let Some(models) = self.resources.model_services.as_deref_mut() {
                models.refresh_effects()?;
            }
            return Ok(NativeReturn::Continue);
        }
        let target = read::u32_at(arguments, 0).ok();
        let Some(target) = target.filter(|&id| {
            self.tree
                .node(id)
                .is_some_and(|node| node.kind == kind::MODEL_PLANE)
                && self.require_reachable(id)
        }) else {
            return Ok(if matches!(index, 909 | 1027 | 1028) {
                NativeReturn::Value(0)
            } else {
                NativeReturn::Continue
            });
        };
        match index {
            906 if arguments.len() == 12 => {
                let mut selection = format_string(vm, read::u32_at(arguments, 4)?, 0)?;
                let mode = read::u32_at(arguments, 8)?;
                self.command_target_with_buffers(
                    target,
                    LOAD,
                    [mode, 0, 0],
                    &mut CommandBuffers {
                        data1: Some(&mut selection),
                        ..Default::default()
                    },
                )?;
                Ok(NativeReturn::Continue)
            }
            907 if arguments.len() == 8 => {
                self.command_target(
                    target,
                    SET_EFFECTS_MODE,
                    [read::u32_at(arguments, 4)?, 0, 0],
                )?;
                Ok(NativeReturn::Continue)
            }
            908 if arguments.len() == 4 => {
                self.command_target(target, CLEAR_EFFECTS, [0; 3])?;
                Ok(NativeReturn::Continue)
            }
            909 if arguments.len() == 4 => Ok(NativeReturn::Value(
                self.command_target(target, BUSY, [0; 3])?,
            )),
            910 if arguments.len() == 20 => {
                let mut values = [0; 12];
                let index = read::u32_at(arguments, 4)?;
                let destinations = [
                    read::u32_at(arguments, 8)?,
                    read::u32_at(arguments, 12)?,
                    read::u32_at(arguments, 16)?,
                ];
                for destination in destinations {
                    vm.read(destination, 4)?;
                }
                self.command_target_with_buffers(
                    target,
                    ATTRIBUTE,
                    [index, 0, 0],
                    &mut CommandBuffers {
                        data1: Some(&mut values),
                        ..Default::default()
                    },
                )?;
                for (destination, word) in destinations.into_iter().zip(values.chunks_exact(4)) {
                    vm.write(destination, word)?;
                }
                Ok(NativeReturn::Continue)
            }
            911..=916 => self.model_difference_scale(index, target, arguments, vm),
            917 if arguments.len() == 12 => {
                let mut keys = format_string(vm, read::u32_at(arguments, 4)?, 0)?;
                let mode = read::u32_at(arguments, 8)?;
                self.command_target_with_buffers(
                    target,
                    SET_DIFFERENCES,
                    [mode, 0, 0],
                    &mut CommandBuffers {
                        data1: Some(&mut keys),
                        ..Default::default()
                    },
                )?;
                Ok(NativeReturn::Continue)
            }
            918 if arguments.len() == 8 => {
                self.command_target(target, SET_FILTER, [0, read::u32_at(arguments, 4)?, 0])?;
                Ok(NativeReturn::Continue)
            }
            919 if arguments.len() == 16 => {
                let mut rgb = [0; 12];
                rgb.copy_from_slice(&arguments[4..]);
                self.command_target_with_buffers(
                    target,
                    SET_TONE,
                    [0; 3],
                    &mut CommandBuffers {
                        data1: Some(&mut rgb),
                        ..Default::default()
                    },
                )?;
                Ok(NativeReturn::Continue)
            }
            920 if arguments.len() == 12 => {
                let mut group = format_string(vm, read::u32_at(arguments, 4)?, 0)?;
                let mode = read::u32_at(arguments, 8)?;
                self.set_model_inertia_group(target, &mut group, mode)?;
                Ok(NativeReturn::Continue)
            }
            921 if arguments.len() == 8 => {
                let handle = read::u32_at(arguments, 4)?;
                if handle != 0 {
                    let groups = self.host.integer_map(handle)?.clone();
                    self.command_target(target, RESET_INERTIA_GROUPS, [0; 3])?;
                    for (mut group, mode) in groups {
                        self.set_model_inertia_group(target, &mut group, mode)?;
                    }
                }
                Ok(NativeReturn::Continue)
            }
            924 if arguments.len() == 12 => {
                let enabled = read::u32_at(arguments, 4)?;
                let channel = read::u32_at(arguments, 8)?;
                self.command_target(target, BIND_VOICE, [enabled, channel, 0])?;
                Ok(NativeReturn::Continue)
            }
            926 if arguments.len() == 8 => {
                let destination = read::u32_at(arguments, 4)?;
                vm.read(destination, 1)?;
                let mut keys = [0; MAX_CURRENT_DIFFERENCES_BYTES + 1];
                let len = self.command_target_with_buffers(
                    target,
                    GET_DIFFERENCES,
                    [0; 3],
                    &mut CommandBuffers {
                        data1: Some(&mut keys),
                        ..Default::default()
                    },
                )? as usize;
                if len != 0 {
                    let keys = read::range(&keys, 0, len)?;
                    vm.write(destination, keys)?;
                }
                Ok(NativeReturn::Continue)
            }
            927 | 928 if arguments.len() == 8 => {
                let code = if index == 927 {
                    SET_BLINK_MODE
                } else {
                    SET_LIP_MODE
                };
                self.command_target(target, code, [read::u32_at(arguments, 4)?, 0, 0])?;
                Ok(NativeReturn::Continue)
            }
            929 if arguments.len() == 8 => {
                let mut name = format_string(vm, read::u32_at(arguments, 4)?, 0)?;
                self.command_target_with_buffers(
                    target,
                    SET_WAITING_MOTION,
                    [0; 3],
                    &mut CommandBuffers {
                        data1: Some(&mut name),
                        ..Default::default()
                    },
                )?;
                Ok(NativeReturn::Continue)
            }
            930 if arguments.len() == 4 => {
                self.command_target(target, STOP_WAITING_MOTION, [0; 3])?;
                Ok(NativeReturn::Continue)
            }
            931 if arguments.len() == 8 => {
                self.command_target(target, START_FADE, [0, read::u32_at(arguments, 4)?, 0])?;
                Ok(NativeReturn::Continue)
            }
            1027 if arguments.len() == 8 => {
                let mut name = format_string(vm, read::u32_at(arguments, 4)?, 0)?;
                self.command_target_with_buffers(
                    target,
                    START_ACTION,
                    [0; 3],
                    &mut CommandBuffers {
                        data1: Some(&mut name),
                        ..Default::default()
                    },
                )?;
                Ok(NativeReturn::Value(0))
            }
            1028 if arguments.len() == 4 => Ok(NativeReturn::Value(self.command_target(
                target,
                ACTION_ACTIVE,
                [0; 3],
            )?)),
            1047 | 1048 if arguments.len() == 4 => {
                let code = if index == 1047 {
                    ADVANCE_ACTION
                } else {
                    CLEAR_ACTIONS
                };
                self.command_target(target, code, [0; 3])?;
                Ok(NativeReturn::Continue)
            }
            _ => Err(Error::new(vm.pc, "KCS native 参数字节数不匹配")),
        }
    }

    fn set_model_inertia_group(&mut self, target: u32, group: &mut [u8], mode: u32) -> Result<()> {
        self.command_target_with_buffers(
            target,
            SET_INERTIA_GROUP,
            [0, mode, 0],
            &mut CommandBuffers {
                data0: Some(group),
                ..Default::default()
            },
        )?;
        Ok(())
    }

    fn model_difference_scale(
        &mut self,
        index: u32,
        target: u32,
        arguments: &[u8],
        vm: &Interpreter,
    ) -> Result<NativeReturn> {
        let code = if index < 914 {
            SCALE_DIFFERENCE_SPEED
        } else {
            SCALE_DIFFERENCE_VALUE
        };
        let apply = |host: &mut Self, parameter: Option<&mut [u8]>, multiplier: u32| {
            host.command_target_with_buffers(
                target,
                code,
                [0; 3],
                &mut CommandBuffers {
                    data0: parameter,
                    data1: Some(&mut multiplier.to_le_bytes()),
                    ..Default::default()
                },
            )
        };
        match (index, arguments.len()) {
            (911 | 914, 8) => {
                apply(self, None, read::u32_at(arguments, 4)?)?;
            }
            (912 | 915, 12) => {
                let mut name = format_string(vm, read::u32_at(arguments, 4)?, 0)?;
                apply(self, Some(&mut name), read::u32_at(arguments, 8)?)?;
            }
            (913 | 916, 8) => {
                let handle = read::u32_at(arguments, 4)?;
                if handle != 0 {
                    let entries = self.host.integer_map(handle)?.clone();
                    for (mut name, multiplier) in entries {
                        apply(self, Some(&mut name), multiplier)?;
                    }
                }
            }
            _ => return Err(Error::new(vm.pc, "KCS native 参数字节数不匹配")),
        }
        Ok(NativeReturn::Continue)
    }
}
