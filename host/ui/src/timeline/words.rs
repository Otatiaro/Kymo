//! The text filter of the event list (ADR-076 §2), on a type's qualified
//! name and an event's fields, case aside: one of the plain words at least,
//! every word after `+`, none after `-`.

#[derive(Default)]
pub(super) struct Words {
    /// The text typed, and the one its words were last read from.
    pub text: String,
    pub read: String,
    some: Vec<String>,
    wanted: Vec<String>,
    unwanted: Vec<String>,
}

impl Words {
    /// Reads the words of `text`, which `self.text` becomes.
    pub(super) fn set(&mut self, text: &str) {
        text.clone_into(&mut self.text);
        self.read();
    }

    /// Whether everything the words of `self` keep, those of `before` keep
    /// too: each plain word holds one of `before`'s, or `before` had none;
    /// each word after `+` of `before` is in one of `self`'s; each word after
    /// `-` of `before` holds one of `self`'s. Then the lines `before` kept
    /// are enough to filter again.
    pub(super) fn narrows(&self, before: &Words) -> bool {
        let holds = |longer: &String, shorter: &String| longer.contains(shorter.as_str());
        let some = before.some.is_empty()
            || (!self.some.is_empty()
                && self
                    .some
                    .iter()
                    .all(|word| before.some.iter().any(|old| holds(word, old))));
        let wanted = before
            .wanted
            .iter()
            .all(|old| self.wanted.iter().any(|word| holds(word, old)));
        let unwanted = before
            .unwanted
            .iter()
            .all(|old| self.unwanted.iter().any(|word| holds(old, word)));
        some && wanted && unwanted
    }

    /// Reads the words of `self.text`, after it was typed in.
    pub(super) fn read(&mut self) {
        self.read.clone_from(&self.text);
        self.some.clear();
        self.wanted.clear();
        self.unwanted.clear();
        for word in self.text.split_whitespace() {
            let (list, word) = match (word.strip_prefix('+'), word.strip_prefix('-')) {
                (Some(word), _) => (&mut self.wanted, word),
                (_, Some(word)) => (&mut self.unwanted, word),
                _ => (&mut self.some, word),
            };
            if !word.is_empty() {
                list.push(word.to_lowercase());
            }
        }
    }

    /// Whether a word after `-` leaves out what holds it.
    pub(super) fn excludes(&self) -> bool {
        !self.unwanted.is_empty()
    }

    /// Whether a word leaves a type out.
    pub(super) fn active(&self) -> bool {
        !self.some.is_empty() || !self.wanted.is_empty() || !self.unwanted.is_empty()
    }

    /// Whether the type named `name` in full stays.
    pub(super) fn keeps(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        let has = |word: &String| name.contains(word.as_str());
        (self.some.is_empty() || self.some.iter().any(has))
            && self.wanted.iter().all(has)
            && !self.unwanted.iter().any(has)
    }
}

#[cfg(test)]
mod tests;
