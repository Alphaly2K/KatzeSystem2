use katze_system2::{
    Result,
    host::resources::{ResourceMode, ResourceServices},
};
use std::collections::BTreeMap;

pub(super) struct Attributes {
    values: BTreeMap<i32, [i32; 3]>,
    magnification: f32,
}

impl Attributes {
    pub(super) fn read(expression: &[u8], resources: &mut dyn ResourceServices) -> Result<Self> {
        let mut values = BTreeMap::new();
        for row in section_rows(expression, b"#attribute") {
            let mut row = fields(row);
            if let Some(index) = row.next().and_then(integer) {
                values.entry(index).or_insert_with(|| {
                    std::array::from_fn(|_| row.next().and_then(integer).unwrap_or(0))
                });
            }
        }
        let magnification = if values.is_empty() {
            1.0
        } else {
            resources
                .read(b"m2view.cnf", ResourceMode::LooseFirst)?
                .as_deref()
                .map_or(1.0, magnification)
        };
        Ok(Self {
            values,
            magnification,
        })
    }

    pub(super) fn get(&self, index: u32) -> Option<[i32; 3]> {
        let &[x, y, extra] = self.values.get(&(index as i32))?;
        let scaled = |value: i32| {
            let pixel = value as f32 * self.magnification;
            if !(-2147483648.0..2147483648.0).contains(&pixel) {
                i32::MIN
            } else {
                pixel as i32
            }
        };
        Some([scaled(x), scaled(y), extra])
    }
}

fn fields(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    line.split(u8::is_ascii_whitespace)
        .filter(|word| !word.is_empty())
        .take_while(|word| !matches!(word.first(), Some(b';' | b'/')))
}

fn lines(table: &[u8]) -> impl Iterator<Item = &[u8]> {
    table
        .split(|&byte| byte == 0)
        .next()
        .unwrap_or_default()
        .split(|&byte| byte == b'\n')
}

fn section_rows<'a>(table: &'a [u8], section: &'a [u8]) -> impl Iterator<Item = &'a [u8]> {
    let mut selected = false;
    lines(table).filter_map(move |line| {
        let head = fields(line).next()?;
        if matches!(head.first(), Some(b'#' | b'$')) {
            selected = head.eq_ignore_ascii_case(section);
            None
        } else {
            selected.then_some(line)
        }
    })
}

fn magnification(data: &[u8]) -> f32 {
    let mut take_value = false;
    let mut scale = 1.0;
    for line in lines(data) {
        let field = fields(line).next();
        if take_value {
            scale = field
                .and_then(|field| std::str::from_utf8(field).ok())
                .and_then(|field| field.parse::<f32>().ok())
                .filter(|value| value.is_finite())
                .unwrap_or(scale);
        }
        take_value = field.is_some_and(|field| field.eq_ignore_ascii_case(b"#screenmag"));
    }
    scale
}

fn integer(word: &[u8]) -> Option<i32> {
    std::str::from_utf8(word).ok()?.parse().ok()
}
