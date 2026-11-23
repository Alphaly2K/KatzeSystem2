use super::{SoundState, Source, playback::Playback};
use crate::host::{media::DecodeMode, resources::ResourceServices};
use crate::resource::ResourceMode;
use crate::{Error, Result, read};

impl SoundState {
    pub(super) fn load(
        &mut self,
        record: &[u8],
        services: Option<&mut dyn ResourceServices>,
        output: &mut u32,
        code: u32,
        model_services: bool,
    ) -> Result<()> {
        let grouped = code >= 206;
        let whole = code & 1 != 0;
        let logical = if grouped {
            let groups = self
                .groups
                .as_ref()
                .ok_or_else(|| Error::new(0, "声音任务尚未配置组范围"))?;
            let id = read::u32_at(record, if code <= 207 { 4 } else { 8 })?;
            *output = u32::MAX;
            let group = if code <= 207 {
                groups.get(&id)
            } else {
                groups.values().find(|group| group.id == id)
            };
            let Some(group) = group else {
                return Ok(());
            };
            self.select_channel(group.range)?
        } else {
            let logical = read::u32_at(record, 0)?;
            if code == 181 && logical as i32 >= 64 {
                return Ok(());
            }
            logical
        };
        let record = read::range(record, 0, 0x120)?;
        let options = u32::from_le_bytes(record[0x114..0x118].try_into().unwrap());
        let mode = i32::from_le_bytes(record[0x118..0x11c].try_into().unwrap());
        let duration = i32::from_le_bytes(record[0x11c..0x120].try_into().unwrap());
        let offset = if mode == 0 { 0 } else { 32 };
        let physical = if code == 181 {
            Some(logical.wrapping_add(offset))
        } else {
            logical.checked_add(offset)
        }
        .filter(|&index| index < 64)
        .ok_or_else(|| Error::new(0, "声音装载通道或备用通道超出范围"))?;
        let name = &record[12..272];
        let length = name
            .iter()
            .position(|&byte| byte == 0)
            .ok_or_else(|| Error::new(12, "声音装载名称缺少零结尾"))?;
        let name = &name[..length];
        let services = services.ok_or_else(|| Error::new(0, "宿主未提供声音资源服务"))?;
        let sound = &mut self.channels[physical as usize];
        sound.file.clear();
        sound.clear_voice_metadata();
        sound.source = None;
        sound.playback = Playback::default();
        sound.resampler = super::mix::Resampler::default();
        self.output_replace(physical as usize);
        let sound = &mut self.channels[physical as usize];
        if let Some(pcm) = load_source(&mut self.sources, services, name, whole, self.decode_mode)?
        {
            let mut playback = Playback::new(&pcm, whole, options)?;
            playback.prepare_signal(&pcm, sound.signal_enabled)?;
            sound.file.extend_from_slice(name);
            sound.pcm_volume = 100;
            sound.pcm_pan = 0;
            sound.distance_range = [100.0; 2];
            sound.position = [0.0; 3];
            sound.velocity = [0.0; 3];
            sound.doppler_factor = 1.0;
            sound.source = Some(pcm);
            sound.playback = playback;
        }
        if grouped && sound.source.is_none() {
            return Ok(());
        }
        *output = if grouped {
            physical
        } else {
            u32::from(sound.source.is_some())
        };
        sound.clock.elapsed = 0;
        sound.ramps.active = 0;
        // 209 保留分配后的循环缓存，包括全忙回收只清起点的结果。
        if code != 209 {
            sound.loop_range = [0, -1];
            if !whole && u32::from_le_bytes(record[0x110..0x114].try_into().unwrap()) != 0 {
                if let Some(point) = self.loops.find(name) {
                    sound.loop_range = [point.start, point.end];
                }
            }
        }
        sound.parameters = [mode, duration];
        sound.load_options = options;
        sound.started_tick = u32::MAX;
        let superseded = sound.linked.take();
        sound.grouped = grouped;
        sound.allocation_flags = [0; 2];
        sound.deferred_control = None;
        if mode != 0 && (grouped || whole) {
            sound.linked = Some(physical);
        } else if mode != 0 {
            self.channels[logical as usize].linked = Some(physical);
        }
        self.output_replace(physical as usize);
        if let Some(alternate) =
            superseded.filter(|&alternate| mode == 0 && alternate == physical + 32)
        {
            let track = &mut self.channels[alternate as usize];
            // A direct replacement supersedes an in-progress crossfade on this pair.
            if track.linked.is_none() && track.parameters[0] != 0 && track.is_playing() {
                track.unload();
                track.parameters = [0; 2];
                track.allocation_flags = [0; 2];
                self.output_replace(alternate as usize);
            }
        }
        let sound = &mut self.channels[physical as usize];
        self.lip_track_revision = self.lip_track_revision.wrapping_add(1);
        sound.lip_track_revision = self.lip_track_revision;
        load_metadata(services, name, sound, model_services)
    }
}

fn load_source(
    cache: &mut super::source::Cache,
    services: &mut dyn ResourceServices,
    file: &[u8],
    whole: bool,
    mode: DecodeMode,
) -> Result<Option<Source>> {
    let Some(source) = services.open(file, ResourceMode::LooseFirst)? else {
        return Ok(None);
    };
    if source.is_empty()? {
        return Ok(None);
    }
    if mode == DecodeMode::SessionBound
        && !whole
        && !cfg!(all(target_family = "wasm", target_os = "unknown"))
    {
        return cache.load_on_session(source).map(Some);
    }
    cache.load(source, whole || mode.uses_inline()).map(Some)
}

fn load_metadata(
    services: &mut dyn ResourceServices,
    file: &[u8],
    sound: &mut super::SoundChannel,
    model_services: bool,
) -> Result<()> {
    let stem = metadata_stem(file);
    load_tags(services, stem, &mut sound.tags)?;
    for extension in [b"plv".as_slice(), b"lpb", b"lv", b"dbt"] {
        if extension == b"dbt" && (!model_services || sound.lip_levels.is_some()) {
            break;
        }
        let mut name = services.resolve(b"sound", stem)?;
        name.truncate(
            name.iter()
                .position(|&byte| byte == 0)
                .unwrap_or(name.len()),
        );
        name.truncate(without_extension(&name).len());
        name.push(b'.');
        name.extend(extension);
        if name.len() >= 1024 {
            return Err(Error::new(0, "声音附加资源名称超过缓冲区容量"));
        }
        if let Some(bytes) = services
            .read(&name, ResourceMode::LooseFirst)?
            .filter(|bytes| !bytes.is_empty())
        {
            if bytes.len() > read::MAX_BYTES {
                return Err(Error::new(0, "声音附加资源超过容量"));
            }
            match extension {
                b"plv" => sound.authored_signal = super::signal::AuthoredSignal::parse(&bytes)?,
                b"lpb" => sound.lip_patterns = Some(bytes.into()),
                b"lv" | b"dbt" => sound.lip_levels = Some(bytes.into()),
                _ => unreachable!(),
            }
        }
    }
    Ok(())
}

pub(super) fn metadata_stem(file: &[u8]) -> &[u8] {
    without_extension(
        file.rsplit(|byte| matches!(byte, b'/' | b'\\'))
            .next()
            .unwrap(),
    )
}

pub(super) fn load_tags(
    services: &mut dyn ResourceServices,
    stem: &[u8],
    tags: &mut std::collections::BTreeMap<Vec<u8>, u32>,
) -> Result<()> {
    tags.clear();
    let name = services.resolve(b"tag", stem)?;
    let name = name.split(|&byte| byte == 0).next().unwrap();
    if name.len() >= 1024 {
        return Err(Error::new(0, "声音附加资源名称超过缓冲区容量"));
    }
    if let Some(bytes) = services.read(name, ResourceMode::LooseFirst)? {
        *tags = super::tags::parse(&bytes)?;
    }
    Ok(())
}

fn without_extension(name: &[u8]) -> &[u8] {
    let dot = name
        .iter()
        .rposition(|byte| matches!(byte, b'.' | b'/' | b'\\'))
        .filter(|&position| name[position] == b'.');
    &name[..dot.unwrap_or(name.len())]
}
