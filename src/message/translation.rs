use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

const MAX_PENDING: usize = 512;
const MAX_TEXT_BYTES: usize = 16 * 1024;

#[derive(Clone, Debug)]
pub struct TranslationRequest {
    pub id: u64,
    pub source: Arc<str>,
}

#[derive(Default)]
pub struct TextTranslation {
    online: bool,
    generation: u64,
    next_id: u64,
    replacements: HashMap<Arc<str>, Option<Arc<str>>>,
    pending: HashMap<u64, Arc<str>>,
    queue: VecDeque<TranslationRequest>,
}

impl TextTranslation {
    /// Replacing settings cancels outstanding requests from the old configuration.
    pub fn configure(&mut self, online: bool, replacements: HashMap<Arc<str>, Arc<str>>) {
        self.online = online;
        self.generation = self.generation.wrapping_add(1);
        self.replacements = replacements
            .into_iter()
            .map(|(k, v)| (k, Some(v)))
            .collect();
        self.pending.clear();
        self.queue.clear();
    }

    pub fn enabled(&self) -> bool {
        self.online || !self.replacements.is_empty()
    }

    pub fn peek(&self) -> Option<&TranslationRequest> {
        self.queue.front()
    }

    pub fn consume(&mut self) {
        self.queue.pop_front();
    }

    pub fn complete(&mut self, id: u64, text: Option<Arc<str>>) -> bool {
        let Some(source) = self.pending.remove(&id) else {
            return false;
        };
        self.replacements
            .insert(source, text.filter(|value| valid_text(value)));
        true
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn lookup(&self, source: &str) -> Option<Option<&str>> {
        self.replacements.get(source).map(|value| value.as_deref())
    }

    pub(super) fn request(&mut self, source: &str) -> bool {
        if !self.online || !valid_text(source) {
            return false;
        }
        if self
            .pending
            .values()
            .any(|pending| pending.as_ref() == source)
        {
            return true;
        }
        if self.pending.len() >= MAX_PENDING {
            return false;
        }
        let Some(id) = self.next_id.checked_add(1) else {
            return false;
        };
        self.next_id = id;
        let source: Arc<str> = source.into();
        self.pending.insert(id, source.clone());
        self.queue.push_back(TranslationRequest { id, source });
        true
    }
}

pub(super) fn valid_text(text: &str) -> bool {
    text.len() <= MAX_TEXT_BYTES && !text.trim().is_empty() && !text.contains(['\0', '\u{ffff}'])
}

pub(super) fn write_literal(output: &mut String, text: &str) {
    use std::fmt::Write;
    for (index, character) in text.chars().enumerate() {
        match character {
            '\n' => output.push_str("\\n"),
            '[' | ']' | '\\' => {
                output.push('\\');
                output.push(character);
            }
            // An unclosed number in the preceding markup can consume these.
            '0'..='9' | ';' if index == 0 => {
                write!(output, "\\${};", character as u32).unwrap();
            }
            _ => output.push(character),
        }
    }
}
