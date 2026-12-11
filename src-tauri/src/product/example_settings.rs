use crate::i18n::{Text, text};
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

    fn validate(&self) -> Result<(), Text> {
        if (10..=200).contains(&self.page_size) {
            Ok(())
        } else {
            Err(text!("example.settings.pageSizeRange", min = 10, max = 200))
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
            report_title: text!("example.settings.defaultReportTitle").localized(),
        }
    }
}

impl ModuleSettings for ExampleProjectSettings {
    const NAME: &'static str = "example-report";

    fn validate(&self) -> Result<(), Text> {
        let length = self.report_title.trim().chars().count();
        if (1..=40).contains(&length) {
            Ok(())
        } else {
            Err(text!(
                "example.settings.reportTitleLength",
                min = 1,
                max = 40
            ))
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
