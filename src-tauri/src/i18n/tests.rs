use super::*;
use serde_json::json;

#[test]
fn serializes_messages_as_key_and_params_and_raw_text_as_string() {
    let text = text!("settings.languageInvalid", language = "fr-FR");
    assert_eq!(
        serde_json::to_value(&text).unwrap(),
        json!({ "key": "settings.languageInvalid", "params": { "language": "fr-FR" } })
    );
    assert_eq!(
        serde_json::to_value(text!("settings.languageInvalid")).unwrap(),
        json!({ "key": "settings.languageInvalid" })
    );
    assert_eq!(
        serde_json::to_value(Text::from("os error 5")).unwrap(),
        json!("os error 5")
    );
    let nested = Text::key("outer")
        .with("inner", text!("settings.languageInvalid", language = "x"))
        .with("count", number(3.0));
    let round: Text = serde_json::from_value(serde_json::to_value(&nested).unwrap()).unwrap();
    assert_eq!(round, nested);
}

#[test]
fn renders_in_the_requested_locale_and_logs_in_the_source_locale() {
    let text = text!("settings.languageInvalid", language = "fr-FR");
    assert_eq!(text.render("en-US"), "Invalid display language: fr-FR");
    assert_eq!(text.to_string(), text.render(SOURCE));
    assert_ne!(text.to_string(), text.render("en-US"));
}

#[test]
fn falls_back_to_the_source_locale_then_to_the_key() {
    let text = text!("settings.languageInvalid", language = "x");
    assert_eq!(text.render("fr-FR"), text.render(SOURCE));
    assert_eq!(Text::key("missing.key").render("en-US"), "missing.key");
}

#[test]
fn interpolation_keeps_unknown_placeholders_and_braces() {
    let values = |name: &str| (name == "a").then(|| "1".to_string());
    assert_eq!(interpolate("{a}-{b}-{}-{ a}-{", values), "1-{b}-{}-{ a}-{");
    assert_eq!(interpolate("x {a}{a} y", values), "x 11 y");
}

#[test]
fn plural_forms_follow_the_locale() {
    assert_eq!(plural_category("en-US", Some(1.0)), "one");
    assert_eq!(plural_category("en-US", Some(2.0)), "other");
    assert_eq!(plural_category("zh-CN", Some(1.0)), "other");
    assert_eq!(plural_category("en-US", None), "other");
}

#[test]
fn resolves_preferred_languages_like_the_frontend() {
    assert_eq!(resolve(["en-GB"]), "en-US");
    assert_eq!(resolve(["fr-FR", "zh-TW"]), "zh-CN");
    assert_eq!(resolve(["EN-us"]), "en-US");
    assert_eq!(resolve(["fr-FR"]), SOURCE);
    assert_eq!(resolve([]), SOURCE);
    assert!(valid_preference(SYSTEM));
    assert!(valid_preference("en-US"));
    assert!(!valid_preference("fr-FR"));
}

#[test]
fn every_catalog_parses_and_framework_and_product_regions_are_distinct() {
    for (locale, framework, product) in CATALOGS {
        let framework: Map<String, Value> = serde_json::from_str(framework)
            .unwrap_or_else(|e| panic!("{locale} 框架消息表无效：{e}"));
        let product: Map<String, Value> = serde_json::from_str(product)
            .unwrap_or_else(|e| panic!("{locale} 产品消息表无效：{e}"));
        for region in product.keys() {
            assert!(
                !framework.contains_key(region),
                "{locale} 产品消息表的区域 {region} 与框架重名"
            );
        }
    }
}

#[test]
fn integral_numbers_render_without_a_fraction() {
    let render = |arg: Arg| match arg {
        Arg::Number(n) => n.to_string(),
        Arg::Text(t) => t.to_string(),
    };
    assert_eq!(render(number(3.0)), "3");
    assert_eq!(render(number(2.5)), "2.5");
    assert_eq!(render(number(f64::NAN)), "");
}
