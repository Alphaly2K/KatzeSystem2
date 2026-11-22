use crate::{
    Result,
    audio::SIGNAL_WINDOWS,
    host::model::ModelPlayer,
    kcs::Host,
    task::{Command, CommandBuffers},
};

#[derive(Default)]
pub(super) struct VoiceBinding {
    channel: Option<u32>,
    active: bool,
}

impl VoiceBinding {
    pub(super) fn bind(
        &mut self,
        sender: u32,
        channel: u32,
        enabled: bool,
        host: &mut dyn Host,
    ) -> Result<()> {
        let next = (enabled && channel < 64).then_some(channel);
        if self.channel.is_none() && next.is_none() {
            return Ok(());
        }
        let target = sound_task(sender, host)?;
        if let Some(previous) = self.channel.filter(|&previous| Some(previous) != next) {
            sound_command(host, sender, target, 212, [previous, 0, 0], None)?;
            self.channel = None;
        }
        if let Some(channel) = next {
            sound_command(host, sender, target, 212, [channel, 1, 0], None)?;
            self.channel = next;
        }
        Ok(())
    }

    pub(super) fn player_replaced(&mut self) {
        self.active = false;
    }

    pub(super) fn update(
        &mut self,
        sender: u32,
        player: &mut dyn ModelPlayer,
        host: &mut dyn Host,
    ) -> Result<()> {
        if let Some(channel) = self.channel {
            let target = sound_task(sender, host)?;
            if sound_command(host, sender, target, 186, [channel, 0, 0], None)? != 0 {
                let mut bytes = [0; SIGNAL_WINDOWS * 4];
                let count =
                    sound_command(host, sender, target, 214, [channel, 0, 0], Some(&mut bytes))?
                        .min(SIGNAL_WINDOWS as u32) as usize;
                let mut levels = [0; SIGNAL_WINDOWS];
                for (level, bytes) in levels.iter_mut().zip(bytes.chunks_exact(4)).take(count) {
                    *level = u32::from_le_bytes(bytes.try_into().unwrap());
                }
                player.update_lip_sync(Some(&levels[..count]))?;
                self.active = true;
                return Ok(());
            }
        }
        if self.active {
            player.update_lip_sync(None)?;
            self.active = false;
        }
        Ok(())
    }
}

fn sound_task(sender: u32, host: &mut dyn Host) -> Result<u32> {
    sound_command(host, sender, 0, 35, [0; 3], None)
}

fn sound_command(
    host: &mut dyn Host,
    sender: u32,
    target: u32,
    code: u32,
    data: [u32; 3],
    buffer: Option<&mut [u8]>,
) -> Result<u32> {
    let mut result = 0;
    host.dispatch_task_command(
        Command {
            target,
            sender,
            code,
            data,
        },
        &mut CommandBuffers {
            data1: buffer,
            ..Default::default()
        },
        &mut result,
    )?;
    Ok(result)
}
