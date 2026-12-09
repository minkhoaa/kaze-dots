#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FocusManager {
    order: Vec<u64>,
    current: Option<usize>,
}

impl FocusManager {
    pub fn set_order(&mut self, order: Vec<u64>) {
        let focused = self.focused();
        self.order = order;
        self.current =
            focused.and_then(|id| self.order.iter().position(|candidate| *candidate == id));
    }
    pub fn focused(&self) -> Option<u64> {
        self.current
            .and_then(|index| self.order.get(index).copied())
    }
    pub fn focus(&mut self, id: u64) -> bool {
        if let Some(index) = self.order.iter().position(|candidate| *candidate == id) {
            self.current = Some(index);
            true
        } else {
            false
        }
    }
    pub fn traverse(&mut self, reverse: bool) -> Option<u64> {
        if self.order.is_empty() {
            return None;
        }
        let len = self.order.len();
        let index = match self.current {
            Some(index) if reverse => (index + len - 1) % len,
            Some(index) => (index + 1) % len,
            None if reverse => len - 1,
            None => 0,
        };
        self.current = Some(index);
        self.focused()
    }
}
