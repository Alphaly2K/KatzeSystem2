use super::transform::IDENTITY;
use crate::kcs::{ParticleHost, ScriptRandom, matrix_sin_cos, multiply_matrix, transform_vector};

pub(super) struct Blur {
    half_canvas: [f32; 2],
    half_width: f32,
    strip_height: f32,
    jitter: f32,
    matrix: [f32; 16],
    base_color: [u8; 3],
    color_spread: [u8; 3],
}

impl Blur {
    pub(super) fn new(host: &mut ParticleHost, image: [f32; 2], random: &mut ScriptRandom) -> Self {
        let parameters = host.parameters.map(f32::from_bits);
        let base_color = std::array::from_fn(|i| truncate(parameters[9 + i]) as u8);
        let color_spread = std::array::from_fn(|i| truncate(parameters[12 + i]) as u8);
        let count = host.quads.len().max(1) as f32;
        let uv_step = 1. / count;
        for (index, quad) in host.quads.iter_mut().enumerate() {
            let color = std::array::from_fn(|_| channel(base_color[0], color_spread[0], random));
            random.next_float();
            random.next_float();
            let color = pack_color(color, 0);
            let top = index as f32 * uv_step;
            for (corner, vertex) in quad.iter_mut().enumerate() {
                vertex.uv = [(corner & 1) as f32, top + (corner >> 1) as f32 * uv_step];
                vertex.color = color;
            }
        }
        Self {
            half_canvas: host.surface_size.map(|v| v as f32 * 0.5),
            half_width: image[0] * 0.5,
            strip_height: image[0] / count,
            jitter: parameters[3],
            matrix: strip_matrix(
                [parameters[4] / 100., parameters[5] / 100.],
                [parameters[6], parameters[7], parameters[8]],
            ),
            base_color,
            color_spread,
        }
    }

    pub(super) fn update(&self, host: &mut ParticleHost, random: &mut ScriptRandom) {
        let jittering = truncate(f32::from_bits(host.parameters[0])) != 0;
        let mut matrix = self.matrix;
        for axis in 0..2 {
            matrix[12 + axis] = f32::from_bits(host.parameters[1 + axis]) - self.half_canvas[axis];
        }
        for (index, quad) in host.quads.iter_mut().enumerate() {
            let color = pack_color(
                std::array::from_fn(|i| channel(self.base_color[i], self.color_spread[i], random)),
                255,
            );
            let top = index as f32 * self.strip_height;
            for (corner, vertex) in quad.iter_mut().enumerate() {
                let mut x = if corner & 1 == 0 {
                    -self.half_width
                } else {
                    self.half_width
                };
                if jittering {
                    let amount = if random.next_integer() & 0x7f == 0 {
                        self.jitter * 50.
                    } else {
                        self.jitter
                    };
                    x += (random.next_float() * 2. - 1.) * amount;
                }
                let y = top + (corner >> 1) as f32 * self.strip_height;
                let [x, y, z, w] = transform_vector([x, y, 0., 1.], matrix);
                vertex.position = [x, y, z];
                vertex.rhw = w;
                vertex.color = color;
            }
        }
    }
}

fn strip_matrix(scale: [f32; 2], angles: [f32; 3]) -> [f32; 16] {
    let mut matrix = IDENTITY;
    matrix[0] = scale[0];
    matrix[5] = scale[1];
    for (axis, angle) in angles.into_iter().enumerate() {
        let radians = f64::from(angle).to_radians() as f32;
        let angle = truncate(radians * 1000.) as f32 / 1000.;
        let (sine, cosine) = matrix_sin_cos(angle);
        let mut rotation = IDENTITY;
        let [a, b] = [[1, 2], [2, 0], [0, 1]][axis];
        rotation[5 * a] = cosine;
        rotation[5 * b] = cosine;
        rotation[4 * a + b] = sine;
        rotation[4 * b + a] = -sine;
        matrix = multiply_matrix(rotation, matrix);
    }
    matrix
}

fn truncate(value: f32) -> i32 {
    if (-2147483648.0..2147483648.0).contains(&value) {
        value as i32
    } else {
        i32::MIN
    }
}

fn channel(base: u8, spread: u8, random: &mut ScriptRandom) -> u8 {
    (f32::from(base) + random.next_float() * f32::from(spread)).min(255.) as u8
}

fn pack_color([blue, green, red]: [u8; 3], alpha: u8) -> u32 {
    u32::from_le_bytes([blue, green, red, alpha])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Result;

    #[test]
    fn strips_keep_startup_uv_and_consume_the_shared_random_streams() -> Result<()> {
        let mut host = ParticleHost {
            surface_size: [1279, 719],
            ..ParticleHost::default()
        };
        let parameters = [
            0_f32, 120., 220., 2., 100., 100., 0., 0., 0., 120., 160., 200., 0., 0., 0.,
        ];
        host.parameters[..parameters.len()].copy_from_slice(&parameters.map(f32::to_bits));
        host.reset_quads(4, [63., 191.])?;
        let mut random = ScriptRandom::seeded(7);
        let mut expected_random = random.clone();
        let blur = Blur::new(&mut host, [63., 191.], &mut random);
        assert_eq!(host.quads[1][2].position, [0., 191., 0.]);
        assert_eq!(host.quads[1][2].uv, [0., 0.5]);
        assert_eq!(host.quads[1][2].color, 0x0078_7878);

        host.surface_size = [100, 100];
        host.parameters[5] = 0;
        blur.update(&mut host, &mut random);
        assert_eq!(host.quads[0][0].position, [-551., -139.5, 0.]);
        assert_eq!(host.quads[0][2].position, [-551., -123.75, 0.]);
        assert_eq!(host.quads[1][2].uv, [0., 0.5]);
        assert_eq!(host.quads[1][2].color, 0xffc8_a078);
        assert_eq!(host.quads[1][2].rhw, 1.);
        for _ in 0..32 {
            expected_random.next_float();
        }
        assert_eq!(random.next_float(), expected_random.next_float());
        assert_eq!(random.next_integer(), expected_random.next_integer());
        Ok(())
    }
}
