use super::Transform;
use crate::kcs::{ParticleHost, ScriptRandom, transform_vector};

#[derive(Clone, Copy)]
struct Sprite {
    position: [f32; 3],
    center: [f32; 2],
    scale: f32,
    angle: f32,
    alpha: u8,
}

impl Default for Sprite {
    fn default() -> Self {
        Self {
            position: [0.; 3],
            center: [0.; 2],
            scale: 1.,
            angle: 0.,
            alpha: 255,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Falling,
    Fading,
    Finished,
}

struct Head {
    sprite: Sprite,
    start: [f32; 3],
    end_y: f32,
    previous: [f32; 3],
    phase: Phase,
    age: i32,
    fade_alpha: u8,
}

#[derive(Default)]
struct Trail {
    sprite: Sprite,
    age: Option<usize>,
}

pub(super) struct VerticalTrail {
    image: [f32; 2],
    heads: Vec<Head>,
    trails: Vec<Trail>,
    trails_per_head: usize,
    active_heads: usize,
}

impl VerticalTrail {
    pub(super) fn new(host: &ParticleHost, image: [f32; 2], random: &mut ScriptRandom) -> Self {
        let parameters = host.parameters.map(f32::from_bits);
        let group_width = (integer(f64::from(parameters[0])) as u32).max(1) as usize;
        let heads_count = host.quads.len() / group_width;
        let trails_per_head = group_width - 1;
        let prefill = integer(f64::from(parameters[2])) != 0;
        let mut heads = Vec::with_capacity(heads_count);
        let mut trails = Vec::with_capacity(heads_count * trails_per_head);
        for _ in 0..heads_count {
            let head = Head::spawn(image, &parameters, 255, prefill, random);
            for _ in 0..trails_per_head {
                let mut trail = Trail::default();
                trail.reset(head.sprite);
                trails.push(trail);
            }
            heads.push(head);
        }
        Self {
            image,
            heads,
            trails,
            trails_per_head,
            active_heads: if prefill { heads_count } else { 0 },
        }
    }

    pub(super) fn update(&mut self, delta: u32, words: &[u32; 32], random: &mut ScriptRandom) {
        let parameters = words.map(f32::from_bits);
        let frequency = integer(f64::from(parameters[4])).max(1) as u32;
        let mut restart = frequency == 1 || random.next_integer().is_multiple_of(frequency);
        let age_step = integer(f64::from(delta as f32));
        let duration = parameters[1];
        let fade_begin = (f64::from(duration) * f64::from(0.9_f32)) as f32;
        for index in 0..self.active_heads {
            let head = &mut self.heads[index];
            let first = index * self.trails_per_head;
            let trails = &mut self.trails[first..first + self.trails_per_head];
            if restart && head.phase == Phase::Finished {
                *head = Head::spawn(self.image, &parameters, head.sprite.alpha, false, random);
                head.previous = head.sprite.position;
                for trail in &mut *trails {
                    trail.reset(head.sprite);
                }
                restart = frequency == 1;
            }
        }
        for index in 0..self.active_heads {
            let head = &mut self.heads[index];
            head.advance(duration, fade_begin, random);
            let first = index * self.trails_per_head;
            let trails = &mut self.trails[first..first + self.trails_per_head];
            if let Some(trail) = trails.iter_mut().find(|trail| trail.age.is_none()) {
                if head.previous != head.sprite.position {
                    trail.sprite.angle = head.sprite.angle;
                }
                trail.sprite.center = head.sprite.center;
                trail.sprite.scale = head.sprite.scale;
                trail.age = Some(0);
            }
            for trail in trails {
                if let Some(age) = trail.age {
                    trail.sprite.position = head.sprite.position;
                    trail.sprite.alpha = (127. + 128. * f64::from(random.next_float())) as u8;
                    let age = age + 1;
                    trail.age = (age <= self.trails_per_head).then_some(age);
                }
            }
            head.previous = head.sprite.position;
            head.age = head.age.wrapping_add(age_step);
        }
    }

    pub(super) fn write_mesh(&self, host: &mut ParticleHost) {
        let sprites = self
            .heads
            .iter()
            .map(|head| head.sprite)
            .chain(self.trails.iter().map(|trail| trail.sprite));
        for (sprite, quad) in sprites.zip(&mut host.quads) {
            let mut transform = Transform::default();
            transform.set_scale([sprite.scale, sprite.scale, 1.]);
            transform.set_rotation([0., 0., sprite.angle]);
            let mut matrix = *transform.matrix();
            matrix[12..15].copy_from_slice(&sprite.position);
            for (corner, vertex) in quad.iter_mut().enumerate() {
                let [x, y, z, w] = transform_vector(
                    [
                        (corner & 1) as f32 * self.image[0] - sprite.center[0],
                        (corner >> 1) as f32 * self.image[1] - sprite.center[1],
                        0.,
                        1.,
                    ],
                    matrix,
                );
                vertex.position = [x, y, z];
                vertex.rhw = w;
                vertex.color = 0x00ff_ffff | (u32::from(sprite.alpha) << 24);
            }
        }
    }
}

impl Head {
    fn spawn(
        image: [f32; 2],
        parameters: &[f32; 32],
        alpha: u8,
        prefill: bool,
        random: &mut ScriptRandom,
    ) -> Self {
        let scale = ((1. + f64::from(random.next_float())) * f64::from(0.1_f32)) as f32;
        let x = (random.next_integer() % 1400).wrapping_sub(100) as f32;
        let z = if integer(f64::from(parameters[3])) == 0 {
            0.
        } else {
            (random.next_integer() % 900) as f32
        };
        let start = [x, -100., z];
        let end_y = (620. + 300. * f64::from(random.next_float())) as f32;
        let angle = (f64::from(random.next_float()) * f64::from(std::f32::consts::PI)) as f32;
        let age = if prefill {
            integer(f64::from(random.next_float()) * f64::from(parameters[1]))
        } else {
            0
        };
        Self {
            sprite: Sprite {
                position: start,
                center: image.map(|size| size * 0.5),
                scale,
                angle,
                alpha,
            },
            start,
            end_y,
            previous: [0.; 3],
            phase: Phase::Falling,
            age,
            fade_alpha: 0,
        }
    }

    fn advance(&mut self, duration: f32, fade_begin: f32, random: &mut ScriptRandom) {
        if self.phase == Phase::Finished {
            return;
        }
        let age = self.age as f32;
        let end = [self.start[0], self.end_y, 0.];
        self.sprite.position =
            std::array::from_fn(|axis| interpolate(self.start[axis], end[axis], 0., duration, age));
        match self.phase {
            Phase::Falling => {
                self.sprite.alpha = (120 + random.next_integer() % 135) as u8;
                if self.age > integer(f64::from(fade_begin)) {
                    self.phase = Phase::Fading;
                    self.fade_alpha = self.sprite.alpha;
                }
            }
            Phase::Fading => {
                self.sprite.alpha = integer(f64::from(interpolate(
                    f32::from(self.fade_alpha),
                    0.,
                    fade_begin,
                    duration,
                    age,
                ))) as u8;
                if age > duration {
                    self.phase = Phase::Finished;
                    self.sprite.alpha = 0;
                }
            }
            Phase::Finished => {}
        }
    }
}

impl Trail {
    fn reset(&mut self, head: Sprite) {
        self.age = None;
        self.sprite.position = head.position;
        self.sprite.center = head.center;
        self.sprite.alpha = head.alpha;
    }
}

fn integer(value: f64) -> i32 {
    if (-9223372036854775808.0..9223372036854775808.0).contains(&value) {
        value as i64 as i32
    } else {
        0
    }
}

fn interpolate(from: f32, to: f32, first: f32, end: f32, time: f32) -> f32 {
    if time <= first {
        from
    } else if time >= end {
        to
    } else {
        let [from, to, first, end, time] = [from, to, first, end, time].map(f64::from);
        (from + (time - first) / (end - first) * (to - from)) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heads_restart_after_the_fade_and_keep_the_incomplete_group() -> crate::Result<()> {
        let mut host = ParticleHost::default();
        let words = [3_f32, 0., 1., 0., 1.].map(f32::to_bits);
        host.parameters[..words.len()].copy_from_slice(&words);
        host.reset_quads(7, [32., 16.])?;
        let remainder = host.quads[6];
        let mut random = ScriptRandom::seeded(7);
        let mut effect = VerticalTrail::new(&host, [32., 16.], &mut random);
        effect.write_mesh(&mut host);
        assert_eq!(effect.heads.len(), 2);
        assert_eq!(effect.trails.len(), 4);
        assert_eq!(host.quads[0][0].color, u32::MAX);

        effect.update(1, &host.parameters, &mut random);
        assert!(effect.heads[0].phase == Phase::Falling);
        assert_eq!(effect.trails[0].age, Some(1));
        effect.update(1, &host.parameters, &mut random);
        assert!(effect.heads[0].phase == Phase::Fading);
        effect.update(1, &host.parameters, &mut random);
        effect.write_mesh(&mut host);
        assert_eq!(host.quads[0][0].color, 0x00ff_ffff);
        assert!(effect.heads[0].phase == Phase::Finished);

        effect.update(1, &host.parameters, &mut random);
        effect.write_mesh(&mut host);
        assert!(effect.heads[0].phase == Phase::Falling);
        assert_ne!(host.quads[0][0].color >> 24, 0);
        assert_eq!(host.quads[6], remainder);
        Ok(())
    }
}
