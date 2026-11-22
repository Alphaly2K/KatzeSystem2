use super::{
    Transform,
    particle_curve::{Path, TwoPointPath},
};
use crate::kcs::{ParticleHost, ScriptRandom, transform_vector};

#[derive(Clone, Copy)]
enum Phase {
    FadeIn,
    Travel(i32),
    FadeOut(i32),
    Respawn,
}

struct Spark {
    age: i32,
    phase: Phase,
    path: Path,
    position: [f32; 3],
    angle: f32,
    scale: f32,
    alpha: u8,
    green: [u8; 4],
    region: [f32; 2],
}

struct Settings {
    origin: TwoPointPath,
    scale: f32,
    stride: f32,
    times: [i32; 3],
    bend: f32,
    horizontal_bias: f32,
    horizontal_spread: f32,
    vertical_direction: i32,
    vertical_spread: f32,
}

pub(super) struct ArcSpark {
    image: [f32; 2],
    settings: Settings,
    sparks: Vec<Spark>,
    active: usize,
}

impl ArcSpark {
    pub(super) fn new(host: &ParticleHost, image: [f32; 2], random: &mut ScriptRandom) -> Self {
        let p = host.parameters.map(f32::from_bits);
        let settings = Settings {
            origin: TwoPointPath::new_extended([[p[1], p[2], 0.], [p[3], p[4], 0.]], 100., 1.),
            scale: percent(p[5]),
            stride: p[6],
            times: [p[7], p[8], p[9]].map(|n| integer(f64::from(n))),
            bend: p[10],
            horizontal_bias: percent(p[11]),
            horizontal_spread: percent(p[12]),
            vertical_direction: integer(f64::from(p[13])),
            vertical_spread: percent(p[14]),
        };
        let count = host.quads.len();
        let prefill = integer(f64::from(p[15])) != 0;
        let active = if prefill { count / 2 } else { count.min(1) };
        let sparks = (0..count)
            .map(|index| {
                let mut spark = settings.spawn(random);
                if prefill && index < active {
                    spark.age =
                        integer(f64::from(random.next_float()) * f64::from(settings.duration()));
                }
                spark
            })
            .collect();
        Self {
            image,
            settings,
            sparks,
            active,
        }
    }

    pub(super) fn update(&mut self, delta: u32, random: &mut ScriptRandom) {
        if !self.sparks.is_empty() && random.next_integer().is_multiple_of(10) {
            self.active = (self.active + 1).min(self.sparks.len());
        }
        let delta = integer(f64::from(delta as f32));
        let [fade_in, travel, fade_out] = self.settings.times;
        for spark in &mut self.sparks[..self.active] {
            match spark.phase {
                Phase::Respawn => *spark = self.settings.spawn(random),
                phase => {
                    spark.position = spark.path.at(spark.age as f32);
                    match phase {
                        Phase::FadeIn => {
                            spark.alpha = alpha(0., 255., spark.age, fade_in);
                            if spark.age > fade_in {
                                spark.phase = Phase::Travel(spark.age);
                            }
                        }
                        Phase::Travel(start) => {
                            if spark.age.wrapping_sub(start) > travel {
                                spark.phase = Phase::FadeOut(spark.age);
                            }
                        }
                        Phase::FadeOut(start) => {
                            let age = spark.age.wrapping_sub(start);
                            spark.alpha = alpha(255., 0., age, fade_out);
                            if age > fade_out {
                                spark.phase = Phase::Respawn;
                            }
                        }
                        Phase::Respawn => unreachable!(),
                    }
                }
            }
            spark.age = spark.age.wrapping_add(delta);
        }
    }

    pub(super) fn write_mesh(&self, host: &mut ParticleHost) {
        for (spark, quad) in self.sparks.iter().zip(&mut host.quads) {
            let mut transform = Transform::default();
            transform.set_scale([spark.scale, spark.scale, 1.]);
            transform.set_rotation([0., 0., spark.angle]);
            let mut matrix = *transform.matrix();
            matrix[12..15].copy_from_slice(&spark.position);
            for (corner, vertex) in quad.iter_mut().enumerate() {
                let x = (corner & 1) as f32;
                let y = (corner >> 1) as f32;
                let point = transform_vector(
                    [(x - 0.5) * self.image[0], (y - 0.5) * self.image[1], 0., 1.],
                    matrix,
                );
                vertex.position.copy_from_slice(&point[..3]);
                vertex.rhw = point[3];
                vertex.color = (u32::from(spark.alpha) << 24)
                    | 0x00ff_0000
                    | (u32::from(spark.green[corner]) << 8);
                vertex.uv = [spark.region[0] + x * 0.5, spark.region[1] + y * 0.5];
            }
        }
    }
}

impl Settings {
    fn duration(&self) -> i32 {
        self.times.into_iter().fold(0, i32::wrapping_add)
    }

    fn spawn(&self, random: &mut ScriptRandom) -> Spark {
        let region = [[0., 0.], [0.5, 0.], [0., 0.5]][(random.next_integer() % 3) as usize];
        let scale = stepped(self.scale, random.next_float());
        let green = std::array::from_fn(|_| (255. * f64::from(random.next_float())) as u8);
        let origin = self
            .origin
            .at((100. * f64::from(random.next_float())) as f32);
        let angle = (f64::from(random.next_float()) * f64::from(std::f32::consts::PI)) as f32;
        let x = (f64::from(self.horizontal_spread) * f64::from(random.next_float())
            - f64::from(self.horizontal_bias)) as f32;
        let vertical = f64::from(self.vertical_spread) * f64::from(random.next_float());
        let y = match self.vertical_direction {
            1 => -(vertical + f64::from(0.05f32)),
            2 => vertical - f64::from(self.vertical_spread) * 0.5,
            _ => vertical + f64::from(0.05f32),
        } as f32;
        let mut point = advance(origin, normalized([x, y]), self.stride, random);
        let [x, y] = normalized([point[0] - origin[0], point[1] - origin[1]]);
        let (sin, cos) = 50f32.to_radians().sin_cos();
        let rotate = |sin: f32| {
            [
                (f64::from(cos) * f64::from(x) - f64::from(sin) * f64::from(y)) as f32,
                (f64::from(cos) * f64::from(y) + f64::from(sin) * f64::from(x)) as f32,
            ]
        };
        let lower = rotate(-sin);
        let upper = rotate(sin);
        let spread = std::array::from_fn::<_, 2, _>(|i| (upper[i] - lower[i]).abs());
        let mut points = vec![origin, point];
        for _ in 0..4 {
            let [dx, dy] = spread
                .map(|span| (f64::from(span) * (f64::from(random.next_float()) - 0.5)) as f32);
            point = advance(point, normalized([x + dx, y + dy]), self.stride, random);
            points.push(point);
            if random.next_integer().is_multiple_of(15) {
                break;
            }
        }
        Spark {
            age: 0,
            phase: Phase::FadeIn,
            path: Path::new_extended(points, self.duration() as f32, self.bend),
            position: origin,
            angle,
            scale,
            alpha: 0,
            green,
            region,
        }
    }
}

fn percent(value: f32) -> f32 {
    (f64::from(value) / 100.) as f32
}

fn stepped(base: f32, factor: f32) -> f32 {
    (f64::from(base) * f64::from(factor) + f64::from(base)) as f32
}

fn normalized([x, y]: [f32; 2]) -> [f32; 2] {
    let length_squared = (f64::from(x) * f64::from(x) + f64::from(y) * f64::from(y)) as f32;
    let length = length_squared.sqrt();
    if length > 0. {
        [x / length, y / length]
    } else {
        [x, y]
    }
}

fn advance(
    point: [f32; 3],
    direction: [f32; 2],
    stride: f32,
    random: &mut ScriptRandom,
) -> [f32; 3] {
    let distance = stepped(stride, random.next_float());
    [
        point[0] + direction[0] * distance,
        point[1] + direction[1] * distance,
        0.,
    ]
}

fn integer(value: f64) -> i32 {
    if (-2147483648. ..2147483648.).contains(&value) {
        value as i32
    } else {
        i32::MIN
    }
}

fn alpha(from: f64, to: f64, age: i32, duration: i32) -> u8 {
    if age <= 0 {
        from as u8
    } else if age >= duration {
        to as u8
    } else {
        (f64::from(age) / f64::from(duration) * (to - from) + from) as f32 as u8
    }
}
