pub struct State {
    items: Vec<u8>,
}

impl State {
    pub fn new() -> Result<State, ()> {
        let state = State { items: Vec::new() };
        Ok(state)
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn twice(&self) -> usize {
        self.len() + self.len()
    }
}
