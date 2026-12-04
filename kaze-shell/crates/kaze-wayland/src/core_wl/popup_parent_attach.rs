#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct XdgPopupId(pub u64);

pub type PopupParentAttach = Box<dyn FnOnce(XdgPopupId)>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn attach_callback_receives_popup_id() {
        let attached = Rc::new(Cell::new(None));
        let slot = Rc::clone(&attached);
        let attach: PopupParentAttach = Box::new(move |id| {
            slot.set(Some(id));
        });
        attach(XdgPopupId(7));
        assert_eq!(attached.get(), Some(XdgPopupId(7)));
    }
}
