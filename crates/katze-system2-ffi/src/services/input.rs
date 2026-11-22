use super::{Host, Status, callback_status};
use katze_system2::{
    Error, Result,
    host::input::{DeviceBinding, InputDevice, KeySample, PointerSample},
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct KeyBinding {
    enabled: u32,
    codes: [[u8; 4]; 4],
    repeat: [[u32; 4]; 4],
}

impl From<KeyBinding> for DeviceBinding {
    fn from(value: KeyBinding) -> Self {
        Self {
            enabled: value.enabled,
            codes: value.codes,
            repeat: value.repeat,
        }
    }
}

pub type ConfigureInput = unsafe extern "C" fn(u64, *const KeyBinding, usize) -> Status;

#[repr(C)]
#[derive(Default)]
pub struct InputState {
    key: u32,
    group: u32,
    repeat: u32,
    x: i32,
    y: i32,
    value: u32,
    history: [u8; 32],
}

pub type Input = unsafe extern "C" fn(u64, u32, *mut InputState) -> Status;

#[repr(u32)]
enum Operation {
    Poll = 1,
    Pointer,
    Key,
    TakeWheel,
    Foreground,
    Finish,
    Commit,
    History,
    ShowCursor,
    CursorVisible,
    SetPointer,
    ClearKeys,
    CancelWheelRepeat,
    ClearTouches,
}

impl Host {
    pub(crate) fn configure_input(self, bindings: &[DeviceBinding; 80]) -> Result<()> {
        if let Some(configure) = self.0.configure_input {
            let bindings = bindings.map(|binding| KeyBinding {
                enabled: binding.enabled,
                codes: binding.codes,
                repeat: binding.repeat,
            });
            let status = unsafe { configure(self.0.context, bindings.as_ptr(), bindings.len()) };
            callback_status(status, "configure_input")?;
        }
        Ok(())
    }

    fn input(self, op: Operation, mut state: InputState) -> Result<InputState> {
        if let Some(input) = self.0.input {
            let status = unsafe { input(self.0.context, op as u32, &mut state) };
            if !callback_status(status, "input")? {
                return Err(Error::new(
                    0,
                    "Host input callback did not handle the query",
                ));
            }
        }
        Ok(state)
    }

    fn signal(self, op: Operation) -> Result<()> {
        self.input(op, InputState::default()).map(|_| ())
    }
}

impl InputDevice for Host {
    fn poll(&mut self) -> Result<()> {
        self.signal(Operation::Poll)
    }

    fn pointer(&mut self) -> Result<PointerSample> {
        let state = self.input(Operation::Pointer, InputState::default())?;
        Ok(PointerSample {
            position: [state.x, state.y],
            active: state.value,
        })
    }

    fn key(&mut self, key: u32, group: u32, repeat: bool) -> Result<KeySample> {
        let state = self.input(
            Operation::Key,
            InputState {
                key,
                group,
                repeat: u32::from(repeat),
                ..Default::default()
            },
        )?;
        Ok(KeySample {
            mask: state.value,
            repeat: if self.0.input.is_some() {
                state.repeat
            } else {
                0
            },
        })
    }

    fn take_wheel(&mut self) -> Result<u32> {
        Ok(self
            .input(Operation::TakeWheel, InputState::default())?
            .value)
    }

    fn is_foreground(&mut self) -> Result<bool> {
        Ok(self
            .input(
                Operation::Foreground,
                InputState {
                    value: 1,
                    ..Default::default()
                },
            )?
            .value
            != 0)
    }

    fn finish(&mut self) -> Result<()> {
        self.signal(Operation::Finish)
    }

    fn commit(&mut self) -> Result<()> {
        self.signal(Operation::Commit)
    }

    fn history(&mut self) -> Result<[u8; 32]> {
        Ok(self
            .input(Operation::History, InputState::default())?
            .history)
    }

    fn show_cursor(&mut self, visible: u32) -> Result<()> {
        self.input(
            Operation::ShowCursor,
            InputState {
                value: visible,
                ..Default::default()
            },
        )
        .map(|_| ())
    }

    fn cursor_visible(&mut self) -> Result<u32> {
        Ok(self
            .input(Operation::CursorVisible, InputState::default())?
            .value)
    }

    fn set_pointer(&mut self, [x, y]: [i32; 2]) -> Result<()> {
        self.input(
            Operation::SetPointer,
            InputState {
                x,
                y,
                ..Default::default()
            },
        )
        .map(|_| ())
    }

    fn clear_keys(&mut self) -> Result<()> {
        self.signal(Operation::ClearKeys)
    }

    fn cancel_wheel_repeat(&mut self) -> Result<()> {
        self.signal(Operation::CancelWheelRepeat)
    }

    fn clear_touches(&mut self) -> Result<()> {
        self.signal(Operation::ClearTouches)
    }
}
