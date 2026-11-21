use super::{ObjectFactory, ObjectHost};
use crate::{
    Error, Result,
    graphics::model_plane::{BUSY, LOAD},
    kcs::{Interpreter, NativeReturn, format_string},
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
        let target = read::u32_at(arguments, 0).ok();
        let Some(target) = target.filter(|&id| {
            self.tree
                .node(id)
                .is_some_and(|node| node.kind == kind::MODEL_PLANE)
                && self.require_reachable(id)
        }) else {
            return Ok(if index == 906 {
                NativeReturn::Continue
            } else {
                NativeReturn::Value(0)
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
            909 if arguments.len() == 4 => Ok(NativeReturn::Value(
                self.command_target(target, BUSY, [0; 3])?,
            )),
            _ => Err(Error::new(vm.pc, "KCS native 参数字节数不匹配")),
        }
    }
}
