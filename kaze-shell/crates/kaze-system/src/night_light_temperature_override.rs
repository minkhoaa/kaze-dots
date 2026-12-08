#[derive(Debug, Default)]
pub struct NightLightTemperatureOverride {
    kelvin: Option<i32>,
    owner: Option<u64>,
}

impl NightLightTemperatureOverride {
    pub fn set(&mut self, kelvin: Option<i32>, owner: Option<u64>) -> bool {
        if self.kelvin == kelvin {
            if owner.is_none() {
                self.owner = None;
            }
            return false;
        }
        self.kelvin = kelvin;
        self.owner = kelvin.and(owner);
        true
    }

    pub fn release(&mut self, owner: u64) -> bool {
        self.owner == Some(owner) && self.reset()
    }

    pub fn reset(&mut self) -> bool {
        self.owner = None;
        self.kelvin.take().is_some()
    }

    pub fn kelvin(&self) -> Option<i32> {
        self.kelvin
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_value_preserves_plugin_owner_unless_cli_sets_it() {
        let mut temperature = NightLightTemperatureOverride::default();
        assert!(temperature.set(Some(4200), Some(1)));
        assert!(!temperature.set(Some(4200), Some(2)));
        assert!(!temperature.release(2));
        assert!(temperature.release(1));
        assert!(temperature.set(Some(4200), Some(1)));
        assert!(!temperature.set(Some(4200), None));
        assert!(!temperature.release(1));
        assert_eq!(temperature.kelvin(), Some(4200));
    }
}
