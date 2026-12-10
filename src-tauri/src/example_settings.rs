use crate::settings::ModuleSettings;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExampleSettings {
    pub page_size: u32,
}
impl Default for ExampleSettings {
    fn default() -> Self {
        Self { page_size: 50 }
    }
}

impl ModuleSettings for ExampleSettings {
    const NAME: &'static str = "example";

    fn validate(&self) -> Result<(), String> {
        if (10..=200).contains(&self.page_size) {
            Ok(())
        } else {
            Err("每页条数范围为 10–200".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_passes_validation_and_out_of_range_is_rejected() {
        assert!(ExampleSettings::default().validate().is_ok());
        assert!(ExampleSettings { page_size: 9 }.validate().is_err());
        assert!(ExampleSettings { page_size: 201 }.validate().is_err());
    }
}
