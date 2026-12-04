#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupStep {
    Welcome,
    Appearance,
    Bar,
    Plugins,
    Complete,
}

#[derive(Clone, Debug)]
pub struct SetupWizard {
    step: SetupStep,
    completed: bool,
}

impl Default for SetupWizard {
    fn default() -> Self {
        Self {
            step: SetupStep::Welcome,
            completed: false,
        }
    }
}

impl SetupWizard {
    pub fn step(&self) -> SetupStep {
        self.step
    }
    pub fn completed(&self) -> bool {
        self.completed
    }
    pub fn next(&mut self) {
        self.step = match self.step {
            SetupStep::Welcome => SetupStep::Appearance,
            SetupStep::Appearance => SetupStep::Bar,
            SetupStep::Bar => SetupStep::Plugins,
            SetupStep::Plugins => SetupStep::Complete,
            SetupStep::Complete => SetupStep::Complete,
        };
        self.completed = self.step == SetupStep::Complete;
    }
    pub fn back(&mut self) {
        self.step = match self.step {
            SetupStep::Welcome => SetupStep::Welcome,
            SetupStep::Appearance => SetupStep::Welcome,
            SetupStep::Bar => SetupStep::Appearance,
            SetupStep::Plugins => SetupStep::Bar,
            SetupStep::Complete => SetupStep::Plugins,
        };
        self.completed = false;
    }
}
