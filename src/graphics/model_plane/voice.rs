use crate::{
    Result,
    audio::SIGNAL_WINDOWS,
    host::model::{LipSyncTrack, ModelPlayer},
    kcs::Host,
    task::{Command, CommandBuffers},
};

#[derive(Default)]
pub(super) struct VoiceBinding {
    channel: Option<u32>,
    active: bool,
    authored: Option<(u64, bool)>,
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
        self.authored = None;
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
        self.authored = None;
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
                let revision = lip_track_revision(host, sender, target, channel)?;
                let authored = match (revision, self.authored) {
                    (Some(current), Some((previous, accepted))) if current == previous => accepted,
                    (Some(current), _) => {
                        let accepted = start_lip_track(host, sender, target, channel, player)?;
                        self.authored = Some((current, accepted));
                        accepted
                    }
                    (None, _) => {
                        self.authored = None;
                        false
                    }
                };
                if authored {
                    let cursor = sound_command(host, sender, target, 220, [channel, 0, 0], None)?;
                    player.seek_lip_track(cursor)?;
                    self.active = true;
                    return Ok(());
                }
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
            self.authored = None;
        }
        Ok(())
    }
}

fn lip_track_revision(
    host: &mut dyn Host,
    sender: u32,
    target: u32,
    channel: u32,
) -> Result<Option<u64>> {
    let mut revision = [0; 8];
    let mut available = 0;
    host.dispatch_task_command(
        Command {
            target,
            sender,
            code: 223,
            data: [channel, 0, 0],
        },
        &mut CommandBuffers {
            data0: Some(&mut revision),
            ..Default::default()
        },
        &mut available,
    )?;
    Ok((available != 0).then_some(u64::from_le_bytes(revision)))
}

fn start_lip_track(
    host: &mut dyn Host,
    sender: u32,
    target: u32,
    channel: u32,
    player: &mut dyn ModelPlayer,
) -> Result<bool> {
    let arguments = [channel, 0, 0];
    for (code, kind) in [(221, LipSyncTrack::Pattern), (222, LipSyncTrack::Level)] {
        let len = sound_command(host, sender, target, code, arguments, None)? as usize;
        if len == 0 || len > crate::read::MAX_BYTES {
            continue;
        }
        let mut bytes = vec![0; len];
        let mut started = [0; 4];
        let mut written = 0;
        host.dispatch_task_command(
            Command {
                target,
                sender,
                code,
                data: arguments,
            },
            &mut CommandBuffers {
                data0: Some(&mut started),
                data1: Some(&mut bytes),
                ..Default::default()
            },
            &mut written,
        )?;
        if written as usize == len
            && player.start_lip_track(kind, &bytes, u32::from_le_bytes(started))?
        {
            return Ok(true);
        }
    }
    Ok(false)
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
