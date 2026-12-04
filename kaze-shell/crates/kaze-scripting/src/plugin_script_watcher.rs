use kaze_core::core::file_watcher::{FileWatcher, WatchId, WatchTrigger};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Path, PathBuf},
    rc::Rc,
};

pub struct PluginScriptWatcher {
    watcher: Rc<RefCell<FileWatcher>>,
    entry: PathBuf,
    callback: Rc<RefCell<dyn FnMut()>>,
    ids: BTreeMap<PathBuf, WatchId>,
}

impl PluginScriptWatcher {
    pub fn start(
        watcher: Rc<RefCell<FileWatcher>>,
        entry: PathBuf,
        callback: impl FnMut() + 'static,
    ) -> io::Result<Self> {
        let mut result = Self {
            watcher,
            entry,
            callback: Rc::new(RefCell::new(callback)),
            ids: BTreeMap::new(),
        };
        result.set_module_paths(&[])?;
        Ok(result)
    }
    pub fn set_module_paths(&mut self, paths: &[PathBuf]) -> io::Result<()> {
        let wanted: BTreeSet<_> = std::iter::once(self.entry.as_path())
            .chain(paths.iter().map(PathBuf::as_path))
            .collect();
        let mut watcher = self.watcher.borrow_mut();
        let mut added = BTreeMap::new();
        for path in wanted
            .iter()
            .copied()
            .filter(|path| !self.ids.contains_key(*path))
        {
            let callback = Rc::clone(&self.callback);
            match watcher.watch(
                path,
                move || (callback.borrow_mut())(),
                WatchTrigger::WriteCompleted,
            ) {
                Ok(id) => {
                    added.insert(path.to_path_buf(), id);
                }
                Err(error) => {
                    for id in added.into_values() {
                        watcher.unwatch(id);
                    }
                    return Err(error);
                }
            }
        }
        self.ids.retain(|path, id| {
            let keep = wanted.contains(path.as_path());
            if !keep {
                watcher.unwatch(*id);
            }
            keep
        });
        self.ids.extend(added);
        Ok(())
    }
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.ids.keys().map(PathBuf::as_path)
    }
}

impl Drop for PluginScriptWatcher {
    fn drop(&mut self) {
        if let Ok(mut watcher) = self.watcher.try_borrow_mut() {
            for id in self.ids.values() {
                watcher.unwatch(*id);
            }
        }
    }
}
