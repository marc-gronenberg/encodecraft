use craft::behavior::{DisplayOrder, ItemSource};
use std::borrow::Cow;

/// A line of a table that shows a tree.
pub struct Row<K> {
    pub key: K,
    /// What typing the first letters finds.
    pub text: String,
    pub depth: usize,
    /// `Some` for a line with lines below it: whether they show.
    pub open: Option<bool>,
    /// A heading, which is not selected.
    pub heading: bool,
}

/// The lines as shown, in order.
pub struct Rows<K>(pub Vec<Row<K>>);

impl<K: Clone> DisplayOrder<K> for Rows<K> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn key(&self, at: usize) -> K {
        self.0[at].key.clone()
    }

    fn depth(&self, at: usize) -> usize {
        self.0[at].depth
    }

    fn has_children(&self, at: usize) -> bool {
        self.0[at].open.is_some()
    }

    fn open(&self, at: usize) -> bool {
        self.0[at].open.unwrap_or_default()
    }

    fn is_section(&self, at: usize) -> bool {
        self.0[at].heading
    }

    fn section_stop(&self, at: usize) -> bool {
        self.0[at].heading
    }

    fn text(&self, at: usize) -> Option<Cow<'_, str>> {
        Some(Cow::Borrowed(self.0[at].text.as_str()))
    }
}

impl<K: Clone> ItemSource<K> for Rows<K> {}
