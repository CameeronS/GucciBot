/// Things the user didn't ask for but should hear, such as news. Each one waits until it has really
/// reached them: being written isn't enough, because they may talk over it before it makes a sound.
#[derive(Debug, Clone)]
pub struct Pending<T> {
    waiting: Vec<T>,
    /// Written, but not a word of it has been heard yet as far as we know.
    unheard: Option<T>,
}

impl<T> Default for Pending<T> {
    fn default() -> Self {
        Self { waiting: Vec::new(), unheard: None }
    }
}

impl<T> Pending<T> {
    pub fn waiting(&self) -> &[T] {
        &self.waiting
    }

    pub fn add(&mut self, _item: T) {
        todo!()
    }

    pub fn remove_all(&mut self, _matches: impl Fn(&T) -> bool) {
        todo!()
    }

    /// The bot has put the first match into words. Those are on screen now, but `aloud` they still have to be heard.
    pub fn written(&mut self, _aloud: bool, _matches: impl Fn(&T) -> bool) {
        todo!()
    }

    /// Talking stopped. What nobody heard goes back to the front of the line.
    pub fn stopped(&mut self, _heard: bool) {
        todo!()
    }
}
