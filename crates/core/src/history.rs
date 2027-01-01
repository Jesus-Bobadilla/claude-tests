//! Undo and redo. Every edit keeps the previous project behind an `Arc`, so engines can go on reading an old
//! version while a new one is being edited, and undoing can never be wrong.
use crate::project::Project;
use std::sync::Arc;

const LIMIT: usize = 300;

struct Entry {
    label: String,
    before: Arc<Project>,
}

pub struct Editor {
    now: Arc<Project>,
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    /// Edits with the same key in a row are one step (dragging a slider).
    merge: Option<String>,
    revision: u64,
    saved: u64,
}

impl Editor {
    pub fn new(p: Project) -> Self {
        Self { now: Arc::new(p), undo: vec![], redo: vec![], merge: None, revision: 0, saved: 0 }
    }
    pub fn project(&self) -> &Project {
        &self.now
    }
    /// Immutable copy for other threads. Free.
    pub fn snapshot(&self) -> Arc<Project> {
        self.now.clone()
    }
    /// Changes with every edit, undo and redo.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn edit<T>(&mut self, label: &str, f: impl FnOnce(&mut Project) -> T) -> T {
        self.merge = None;
        self.apply(label, f)
    }
    /// Like `edit`, but joins the previous step while `key` is the same. Call [`Editor::commit`] when the drag ends.
    pub fn edit_merged<T>(&mut self, label: &str, key: &str, f: impl FnOnce(&mut Project) -> T) -> T {
        if self.merge.as_deref() == Some(key) && !self.undo.is_empty() {
            let r = f(Arc::make_mut(&mut self.now));
            self.revision += 1;
            return r;
        }
        let steps = self.revision;
        self.merge = None;
        let r = self.apply(label, f);
        // Without a step of its own, the next call would join somebody else's.
        if self.revision != steps {
            self.merge = Some(key.to_string());
        }
        r
    }
    pub fn commit(&mut self) {
        self.merge = None;
    }
    fn apply<T>(&mut self, label: &str, f: impl FnOnce(&mut Project) -> T) -> T {
        let before = self.now.clone();
        let r = f(Arc::make_mut(&mut self.now));
        if *before != *self.now {
            self.undo.push(Entry { label: label.into(), before });
            if self.undo.len() > LIMIT {
                self.undo.remove(0);
            }
            self.redo.clear();
            self.revision += 1;
        } else {
            self.now = before;
        }
        r
    }
    /// Change that is not a user decision (media analysis, proxies): kept in the whole history.
    pub fn amend(&mut self, mut f: impl FnMut(&mut Project)) {
        f(Arc::make_mut(&mut self.now));
        for e in self.undo.iter_mut().chain(&mut self.redo) {
            f(Arc::make_mut(&mut e.before));
        }
        self.revision += 1;
    }
    pub fn undo(&mut self) -> Option<String> {
        self.merge = None;
        let e = self.undo.pop()?;
        self.redo.push(Entry { label: e.label.clone(), before: std::mem::replace(&mut self.now, e.before) });
        self.revision += 1;
        Some(e.label)
    }
    pub fn redo(&mut self) -> Option<String> {
        self.merge = None;
        let e = self.redo.pop()?;
        self.undo.push(Entry { label: e.label.clone(), before: std::mem::replace(&mut self.now, e.before) });
        self.revision += 1;
        Some(e.label)
    }
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|e| e.label.as_str())
    }
    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|e| e.label.as_str())
    }
    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved
    }
    pub fn mark_saved(&mut self) {
        self.saved = self.revision;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drags_are_one_step() {
        let mut e = Editor::new(Project::default());
        for i in 0..10 {
            e.edit_merged("Renombrar", "name", |p| p.name = format!("{i}"));
        }
        e.commit();
        e.edit_merged("Renombrar", "name", |p| p.name = "z".into());
        e.undo();
        assert_eq!(e.project().name, "9");
        e.undo();
        assert_eq!(e.project().name, "Sin título");
        assert!(e.undo().is_none());
    }
    #[test]
    fn a_drag_that_starts_still_does_not_join_the_previous_step() {
        let mut e = Editor::new(Project::default());
        e.edit("Uno", |p| p.name = "uno".into());
        e.edit_merged("Dos", "k", |_| ());
        e.edit_merged("Dos", "k", |p| p.name = "dos".into());
        e.undo();
        assert_eq!(e.project().name, "uno");
    }
    #[test]
    fn edits_without_changes_leave_no_trace() {
        let mut e = Editor::new(Project::default());
        e.edit("nada", |_| ());
        assert!(e.undo_label().is_none() && !e.is_dirty());
    }
}
