#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event<'a> {
    pub name: &'a str,
    pub data: &'a str,
}

impl<'a> Event<'a> {
    pub fn parse(line: &'a str) -> Option<Self> {
        let (name, data) = line.split_once(">>")?;
        (!name.is_empty()).then_some(Self { name, data })
    }

    pub fn args<const N: usize>(self) -> [&'a str; N] {
        let mut split = self.data.splitn(N, ',');
        std::array::from_fn(|_| split.next().unwrap_or_default())
    }
}
