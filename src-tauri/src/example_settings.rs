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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExampleProjectSettings {
    pub report_title: String,
}
impl Default for ExampleProjectSettings {
    fn default() -> Self {
        Self {
            report_title: "示例报告".into(),
        }
    }
}

impl ModuleSettings for ExampleProjectSettings {
    const NAME: &'static str = "example-report";

    fn validate(&self) -> Result<(), String> {
        let length = self.report_title.trim().chars().count();
        if (1..=40).contains(&length) {
            Ok(())
        } else {
            Err("报告标题须为 1–40 个字符".into())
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

    #[test]
    fn report_title_must_not_be_blank_or_too_long() {
        assert!(ExampleProjectSettings::default().validate().is_ok());
        for title in ["", "  ", &"长".repeat(41)] {
            let settings = ExampleProjectSettings {
                report_title: title.to_string(),
            };
            assert!(settings.validate().is_err(), "{title:?}");
        }
    }
}
