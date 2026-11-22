use crate::{Result, read, text};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Weak,
        atomic::{AtomicU32, Ordering},
    },
};

#[derive(Default)]
// 装载程序持有强引用，停止效果不卸载模块静态状态。
pub(super) struct ModuleStates(BTreeMap<String, Weak<AtomicU32>>);

impl ModuleStates {
    pub(super) fn load(&mut self, name: &[u8]) -> Result<Arc<AtomicU32>> {
        let key = text::cp932(name)?.replace('\\', "/").to_uppercase();
        self.0.retain(|_, state| state.strong_count() != 0);
        if let Some(state) = self.0.get(&key).and_then(Weak::upgrade) {
            return Ok(state);
        }
        let state = Arc::new(AtomicU32::new(1));
        self.0.insert(key, Arc::downgrade(&state));
        Ok(state)
    }
}

pub(super) fn next_c_random(state: &AtomicU32) -> u32 {
    let previous = state
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            Some(n.wrapping_mul(214013).wrapping_add(2531011))
        })
        .unwrap();
    (previous.wrapping_mul(214013).wrapping_add(2531011) >> 16) & 0x7fff
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Rain,
    Notice,
    Anger,
    Sigh,
    Down,
    Sweat,
    Dis,
    Common,
    Note,
    Angry,
    FlowerBurst,
    Exclamation,
    FilmNoise,
    Blur,
    VerticalTrail,
    Asease,
    Surprise,
    Silent,
    Question,
    Sparkle,
    Concentration,
    LegacyConcentration,
    Glint,
    Happy,
    Energy,
    Digi,
    DigiRing,
    Rising,
    Double,
    Shy,
    Warukira,
    Hadou,
    Rising3,
    Protect,
    Dark,
    DarkTriangle,
    Sakura,
    Ice,
    RadialIce,
    ExtendedRadialIce,
    FallSpark,
    SceneIce,
    SceneMagic,
    SceneShards,
    SceneSparkle,
    SceneSuzu,
    Spark,
    LegacySpark,
    ArcSpark,
    ExtendedSpark,
    Arrow,
    Thunder,
    Paper,
    Photon,
    SceneLight,
    SceneWind,
    Rolling,
    CurvedRolling,
    Assault,
    Erase,
    Dash,
    Star,
    Explosion,
    Burst,
    Roundy,
    Roundz,
    Steam,
    Mirror,
    Ring,
    Radiate,
    SwordSpark,
    Emitter,
    Rubble,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

/// 只读取插件标识和常量版本导出，不装载或执行宿主机器码。
pub(super) fn identify(bytes: &[u8]) -> Option<Kind> {
    if bytes.get(..2)? != b"MZ" {
        return None;
    }
    let pe = read::u32_at(bytes, 0x3c).ok()? as usize;
    let header = bytes.get(pe..pe.checked_add(24)?)?;
    if &header[..4] != b"PE\0\0" || u16_at(header, 4)? != 0x14c {
        return None;
    }
    let optional_size = u16_at(header, 20)? as usize;
    let optional_at = pe.checked_add(24)?;
    let optional = bytes.get(optional_at..optional_at.checked_add(optional_size)?)?;
    if u16_at(optional, 0)? != 0x10b || read::u32_at(optional, 92).ok()? == 0 {
        return None;
    }
    let sections_at = optional_at.checked_add(optional_size)?;
    let sections_size = (u16_at(header, 6)? as usize).checked_mul(40)?;
    let sections = bytes.get(sections_at..sections_at.checked_add(sections_size)?)?;
    let offset = |rva: u32| -> Option<usize> {
        for section in sections.chunks_exact(40) {
            let start = read::u32_at(section, 12).ok()?;
            let size = read::u32_at(section, 16).ok()?;
            if let Some(delta) = rva.checked_sub(start).filter(|&n| n < size) {
                return (read::u32_at(section, 20).ok()? as usize).checked_add(delta as usize);
            }
        }
        None
    };
    let exports_at = offset(read::u32_at(optional, 96).ok()?)?;
    let exports = bytes.get(exports_at..exports_at.checked_add(40)?)?;
    let name_at = offset(read::u32_at(exports, 12).ok()?)?;
    let name = read::zstr(bytes, name_at).ok()?;
    let mut kind = if name.eq_ignore_ascii_case(b"rain.ppi") {
        Kind::Rain
    } else if name.eq_ignore_ascii_case(b"em_notice.ppi") {
        Kind::Notice
    } else if name.eq_ignore_ascii_case(b"em_oko.ppi") {
        Kind::Anger
    } else if name.eq_ignore_ascii_case(b"em_sigh.ppi") {
        Kind::Sigh
    } else if name.eq_ignore_ascii_case(b"em_down.ppi") {
        Kind::Down
    } else if name.eq_ignore_ascii_case(b"em_sweat.ppi") {
        Kind::Sweat
    } else if name.eq_ignore_ascii_case(b"em_dis.ppi") {
        Kind::Dis
    } else if name.eq_ignore_ascii_case(b"em_common.ppi") {
        Kind::Common
    } else if name.eq_ignore_ascii_case(b"em_note.ppi") {
        Kind::Note
    } else if name.eq_ignore_ascii_case(b"em_angry.ppi") {
        Kind::Angry
    } else if name.eq_ignore_ascii_case(b"ohanaburst.ppi") {
        Kind::FlowerBurst
    } else if name.eq_ignore_ascii_case(b"em_exclamation.ppi") {
        Kind::Exclamation
    } else if name.eq_ignore_ascii_case(b"filmnoise.ppi") {
        Kind::FilmNoise
    } else if name.eq_ignore_ascii_case(b"prism.ppi") {
        Kind::VerticalTrail
    } else if name.eq_ignore_ascii_case(b"blur.ppi") {
        Kind::Blur
    } else if name.eq_ignore_ascii_case(b"asease.ppi") {
        Kind::Asease
    } else if name.eq_ignore_ascii_case(b"em_suprise.ppi") {
        Kind::Surprise
    } else if name.eq_ignore_ascii_case(b"em_silent.ppi") {
        Kind::Silent
    } else if name.eq_ignore_ascii_case(b"em_question.ppi") {
        Kind::Question
    } else if name.eq_ignore_ascii_case(b"kirakira.ppi") {
        Kind::Sparkle
    } else if name.eq_ignore_ascii_case(b"concent.ppi") {
        Kind::Concentration
    } else if name.eq_ignore_ascii_case(b"em_kyupin.ppi") {
        Kind::Glint
    } else if name.eq_ignore_ascii_case(b"happy.ppi") {
        Kind::Happy
    } else if name.eq_ignore_ascii_case(b"energy.ppi") {
        Kind::Energy
    } else if name.eq_ignore_ascii_case(b"digi.ppi") {
        Kind::Digi
    } else if name.eq_ignore_ascii_case(b"digiring.ppi") {
        Kind::DigiRing
    } else if name.eq_ignore_ascii_case(b"rising4.ppi") {
        Kind::Rising
    } else if name.eq_ignore_ascii_case(b"em_double.ppi") {
        Kind::Double
    } else if name.eq_ignore_ascii_case(b"em_shy.ppi") {
        Kind::Shy
    } else if name.eq_ignore_ascii_case(b"warukira.ppi") {
        Kind::Warukira
    } else if name.eq_ignore_ascii_case(b"hadou.ppi") {
        Kind::Hadou
    } else if name.eq_ignore_ascii_case(b"rising3.ppi") {
        Kind::Rising3
    } else if name.eq_ignore_ascii_case(b"dark.ppi") {
        Kind::Dark
    } else if name.eq_ignore_ascii_case(b"dark_tri.ppi") {
        Kind::DarkTriangle
    } else if name.eq_ignore_ascii_case(b"o_150102.ppi") {
        Kind::Ice
    } else if name.eq_ignore_ascii_case(b"o_150101.ppi") {
        Kind::SceneShards
    } else if name.eq_ignore_ascii_case(b"ice.ppi") {
        Kind::RadialIce
    } else if name.eq_ignore_ascii_case(b"ice2.ppi") {
        Kind::ExtendedRadialIce
    } else if name.eq_ignore_ascii_case(b"fall_spark.ppi") {
        Kind::FallSpark
    } else if name.eq_ignore_ascii_case(b"s_020402.ppi") {
        Kind::SceneIce
    } else if name.eq_ignore_ascii_case(b"s_040101.ppi") {
        Kind::SceneSparkle
    } else if name.eq_ignore_ascii_case(b"s_080102.ppi") {
        Kind::SceneMagic
    } else if name.eq_ignore_ascii_case(b"s_080103.ppi") {
        Kind::SceneSuzu
    } else if name.eq_ignore_ascii_case(b"spark.ppi") {
        Kind::Spark
    } else if name.eq_ignore_ascii_case(b"a_spark.ppi") {
        Kind::ArcSpark
    } else if name.eq_ignore_ascii_case(b"spark_ex.ppi") {
        Kind::ExtendedSpark
    } else if name.eq_ignore_ascii_case(b"s_arrow.ppi") {
        Kind::Arrow
    } else if name.eq_ignore_ascii_case(b"thunder.ppi") {
        Kind::Thunder
    } else if name.eq_ignore_ascii_case(b"paper.ppi") {
        Kind::Paper
    } else if name.eq_ignore_ascii_case(b"a_photon.ppi") {
        Kind::Photon
    } else if name.eq_ignore_ascii_case(b"a_light.ppi") {
        Kind::SceneLight
    } else if name.eq_ignore_ascii_case(b"a_wind.ppi") {
        Kind::SceneWind
    } else if name.eq_ignore_ascii_case(b"rolling.ppi") {
        Kind::Rolling
    } else if name.eq_ignore_ascii_case(b"s_040102.ppi") {
        Kind::Assault
    } else if name.eq_ignore_ascii_case(b"erase.ppi") {
        Kind::Erase
    } else if name.eq_ignore_ascii_case(b"s_040103.ppi") {
        Kind::CurvedRolling
    } else if name.eq_ignore_ascii_case(b"dash.ppi") {
        Kind::Dash
    } else if name.eq_ignore_ascii_case(b"star.ppi") {
        Kind::Star
    } else if name.eq_ignore_ascii_case(b"exprode.ppi") {
        Kind::Explosion
    } else if name.eq_ignore_ascii_case(b"bang2.ppi") {
        Kind::Burst
    } else if name.eq_ignore_ascii_case(b"roundy.ppi") {
        Kind::Roundy
    } else if name.eq_ignore_ascii_case(b"roundz.ppi") {
        Kind::Roundz
    } else if name.eq_ignore_ascii_case(b"steam.ppi") {
        Kind::Steam
    } else if name.eq_ignore_ascii_case(b"mirror.ppi") {
        Kind::Mirror
    } else if name.eq_ignore_ascii_case(b"aoi.ppi") {
        Kind::Ring
    } else if name.eq_ignore_ascii_case(b"radiate.ppi") {
        Kind::Radiate
    } else if name.eq_ignore_ascii_case(b"swordspark.ppi") {
        Kind::SwordSpark
    } else if name.eq_ignore_ascii_case(b"cmnptcl.ppi") {
        Kind::Emitter
    } else if name.eq_ignore_ascii_case(b"rubble.ppi") {
        Kind::Rubble
    } else if name.eq_ignore_ascii_case(b"sakura.ppi") {
        Kind::Sakura
    } else if name.eq_ignore_ascii_case(b"protect.ppi") {
        Kind::Protect
    } else {
        return None;
    };
    let base = read::u32_at(exports, 16).ok()?;
    let count = read::u32_at(exports, 20).ok()?;
    let functions_at = offset(read::u32_at(exports, 28).ok()?)?;
    let function_offset = |ordinal: u32| -> Option<usize> {
        let index = ordinal.checked_sub(base).filter(|&i| i < count)? as usize;
        let at = functions_at.checked_add(index.checked_mul(4)?)?;
        offset(read::u32_at(bytes, at).ok()?)
    };
    if matches!(kind, Kind::Concentration) {
        // Both versions export the same name and version but use different layouts.
        let start = function_offset(1)?;
        let factory = bytes.get(start..start.checked_add(6)?)?;
        kind = match factory {
            [0x55, 0x8b, 0xec, 0x6a, 0x60, 0xe8] => Kind::Concentration,
            [0x6a, 0x40, 0xe8, ..] => Kind::LegacyConcentration,
            _ => return None,
        };
    }
    if matches!(
        kind,
        Kind::Spark | Kind::ExtendedSpark | Kind::ExtendedRadialIce | Kind::Ring
    ) {
        let code_at = function_offset(1)?;
        let code = bytes.get(code_at..)?;
        kind = match (kind, code) {
            (Kind::Spark, [0x6a, 0x40, 0xe8, ..]) => Kind::LegacySpark,
            (Kind::ExtendedSpark, [0x6a, 0x40, 0xe8, ..]) => Kind::ExtendedSpark,
            (Kind::ExtendedRadialIce, [0x6a, 0x48, 0xe8, ..]) => Kind::ExtendedRadialIce,
            (Kind::Spark, [0x55, 0x8b, 0xec, ..])
                if code.get(35..40) == Some(&[0x68, 0x24, 0x03, 0x00, 0x00]) =>
            {
                Kind::Spark
            }
            (Kind::Ring, [0x55, 0x8b, 0xec, 0x68, 0xac, 0x00, 0x00, 0x00, ..]) => Kind::Ring,
            _ => return None,
        };
    }
    let constant = |ordinal: u32| -> Option<u32> {
        let code_at = function_offset(ordinal)?;
        let code = bytes.get(code_at..code_at.checked_add(6)?)?;
        if code[0] != 0xb8 || code[5] != 0xc3 {
            return None;
        }
        read::u32_at(code, 1).ok()
    };
    let version = match kind {
        Kind::Rising3 => 0x0002_0000,
        Kind::Down
        | Kind::Silent
        | Kind::Glint
        | Kind::Energy
        | Kind::Digi
        | Kind::DigiRing
        | Kind::Shy
        | Kind::Mirror
        | Kind::Ring
        | Kind::Radiate
        | Kind::DarkTriangle
        | Kind::Thunder
        | Kind::Emitter
        | Kind::Blur
        | Kind::Protect => 0x0002_0002,
        _ => 0x0002_0001,
    };
    (constant(3)? == version && constant(4)? == 1).then_some(kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn activation_is_shared_until_the_last_loaded_program_is_released() -> Result<()> {
        let mut states = ModuleStates::default();
        let first = states.load(b"\x83\x5c\\Concent.ppi")?;
        assert_eq!(first.load(Ordering::Relaxed), 1);
        first.store(20, Ordering::Relaxed);
        let second = states.load(b"\x83\x5c/concent.PPI")?;
        assert!(Arc::ptr_eq(&first, &second));
        let effect = first.clone();
        drop(first);
        drop(effect);
        assert_eq!(
            states
                .load(b"\x83\x5c/CONCENT.ppi")?
                .load(Ordering::Relaxed),
            20
        );
        assert_eq!(
            states.load(b"other/concent.ppi")?.load(Ordering::Relaxed),
            1
        );
        drop(second);
        let reloaded = states.load(b"\x83\x5c/concent.ppi")?;
        assert_eq!(reloaded.load(Ordering::Relaxed), 1);
        assert_eq!(states.0.len(), 1);
        assert_eq!(
            ModuleStates::default()
                .load(b"\x83\x5c/concent.ppi")?
                .load(Ordering::Relaxed),
            1
        );
        Ok(())
    }
}
