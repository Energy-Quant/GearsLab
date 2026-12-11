//! Shared normal-module rows and basic involute profile presets for cylindrical and rack forms.
use crate::spur::{Invalid, invalid, tr, trf};
use serde_json::Value;

pub(crate) const MIN_MODULE_MM: f64 = 0.5;
pub(crate) const MAX_MODULE_MM: f64 = 20.0;

#[derive(Clone, Copy)]
pub(crate) struct ModuleRow {
    pub series: &'static str,
    pub field: &'static str,
    pub default: &'static str,
    pub modules: &'static [f64],
}

pub(crate) const COMMON_ROW1_MODULES: &[f64] = &[
    1.0, 1.25, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 16.0, 20.0,
];

pub(crate) const MODULE_ROWS: &[ModuleRow] = &[
    ModuleRow { series: "iso", field: "standard_module", default: "2", modules: COMMON_ROW1_MODULES },
    ModuleRow {
        series: "iso2",
        field: "iso2_module",
        default: "2.25",
        modules: &[
            1.125, 1.375, 1.75, 2.25, 2.75, 3.5, 4.5, 5.5, 7.0, 9.0, 11.0, 14.0, 18.0,
        ],
    },
    ModuleRow { series: "gost", field: "standard_module", default: "2", modules: COMMON_ROW1_MODULES },
    ModuleRow { series: "gost1_small", field: "gost_module", default: "0.5", modules: &[0.5, 0.6, 0.8] },
    ModuleRow {
        series: "gost2",
        field: "gost2_module",
        default: "2.25",
        modules: &[
            0.55, 0.7, 0.9, 1.125, 1.375, 1.75, 2.25, 2.75, 3.5, 4.5, 5.5, 7.0, 9.0, 11.0, 14.0,
            18.0,
        ],
    },
    ModuleRow { series: "din", field: "standard_module", default: "2", modules: COMMON_ROW1_MODULES },
    ModuleRow {
        series: "din1_small",
        field: "din_module",
        default: "0.5",
        modules: &[0.5, 0.6, 0.7, 0.8, 0.9],
    },
    ModuleRow {
        series: "din2",
        field: "din2_module",
        default: "2.25",
        modules: &[
            0.55, 0.65, 0.75, 0.85, 0.95, 1.125, 1.375, 1.75, 2.25, 2.75, 3.5, 4.5, 5.5, 7.0, 9.0,
            11.0, 14.0, 18.0,
        ],
    },
];

fn number(v: &Value, key: &'static str, default: f64, min: f64, max: f64) -> Result<f64, Invalid> {
    v.get(key)
        .map_or(Some(default), Value::as_f64)
        .filter(|x| (min..=max).contains(x))
        .ok_or_else(|| {
            invalid(
                key,
                trf!("Допустимый диапазон: {min}–{max}.", "Allowed range: {min}–{max}."),
            )
        })
}

pub(crate) fn row(series: &str) -> Option<&'static ModuleRow> {
    MODULE_ROWS.iter().find(|row| row.series == series)
}

fn listed(module: f64, modules: &[f64]) -> bool {
    modules.iter().any(|x| (*x - module).abs() < 1e-12)
}

/// Resolve `(normal module mm, pressure angle deg, addendum coefficient, clearance coefficient)`.
pub(crate) fn module_and_profile(v: &Value) -> Result<(f64, f64, f64, f64), Invalid> {
    let series = v["series"].as_str().unwrap_or("iso");
    let module = if series == "custom" {
        number(v, "custom_module_mm", 2.0, MIN_MODULE_MM, MAX_MODULE_MM)?
    } else {
        let Some(row) = row(series) else {
            return Err(invalid(
                "series",
                tr("Неизвестный источник модуля.", "Unknown module source."),
            ));
        };
        let text = match v.get(row.field) {
            Some(value) => value
                .as_str()
                .ok_or_else(|| {
                    invalid(
                        row.field,
                        tr(
                            "Выберите модуль из доступного ряда.",
                            "Select a module from the available series.",
                        ),
                    )
                })?,
            None => row.default,
        };
        text.parse::<f64>()
            .ok()
            .filter(|m| listed(*m, row.modules))
            .ok_or_else(|| {
                invalid(
                    row.field,
                    tr(
                        "Выберите модуль из доступного ряда.",
                        "Select a module from the available series.",
                    ),
                )
            })?
    };
    let (angle_deg, addendum, clearance) = match v["profile"].as_str().unwrap_or("iso53") {
        "iso53" | "gost13755" => (20.0, 1.0, 0.25),
        "project25full" => (25.0, 1.0, 0.25),
        "project20stub" => (20.0, 0.8, 0.2),
        "custom" => (
            number(v, "pressure_angle_deg", 20.0, 15.0, 25.0)?,
            number(v, "addendum_coeff", 1.0, 0.8, 1.2)?,
            number(v, "clearance_coeff", 0.25, 0.2, 0.4)?,
        ),
        _ => {
            return Err(invalid(
                "profile",
                tr("Неизвестный исходный профиль.", "Unknown basic profile."),
            ));
        }
    };
    Ok((module, angle_deg, addendum, clearance))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn assert_tuple(v: Value, expected: (f64, f64, f64, f64)) {
        let actual = module_and_profile(&v).unwrap();
        for (a, b) in [
            (actual.0, expected.0),
            (actual.1, expected.1),
            (actual.2, expected.2),
            (actual.3, expected.3),
        ] {
            assert!((a - b).abs() < 1e-12, "{actual:?} != {expected:?}");
        }
    }

    #[test]
    fn legacy_custom_and_project_profiles_parse() {
        assert_tuple(json!({}), (2.0, 20.0, 1.0, 0.25));
        assert_tuple(json!({"series":"gost","standard_module":"8"}), (8.0, 20.0, 1.0, 0.25));
        assert_tuple(json!({"series":"din","standard_module":"5"}), (5.0, 20.0, 1.0, 0.25));
        assert_tuple(json!({"series":"custom","custom_module_mm":0.5}), (0.5, 20.0, 1.0, 0.25));
        assert_tuple(json!({"series":"custom","custom_module_mm":20}), (20.0, 20.0, 1.0, 0.25));
        assert_tuple(
            json!({"series":"custom","custom_module_mm":2.7,"profile":"custom","pressure_angle_deg":22,"addendum_coeff":1.1,"clearance_coeff":0.3}),
            (2.7, 22.0, 1.1, 0.3),
        );
        assert_tuple(json!({"profile":"project25full"}), (2.0, 25.0, 1.0, 0.25));
        assert_tuple(json!({"profile":"project20stub"}), (2.0, 20.0, 0.8, 0.2));
        assert_tuple(json!({"series":"gost1_small","gost_module":"0.8"}), (0.8, 20.0, 1.0, 0.25));
        assert_tuple(json!({"series":"din1_small","din_module":"0.7"}), (0.7, 20.0, 1.0, 0.25));
    }

    #[test]
    fn row_boundaries_and_foreign_values_are_enforced() {
        for (series, field, value) in [
            ("gost", "standard_module", "20"),
            ("din", "standard_module", "1"),
            ("gost1_small", "gost_module", "0.5"),
            ("din1_small", "din_module", "0.9"),
            ("iso", "standard_module", "20"),
            ("gost2", "gost2_module", "0.55"),
            ("din2", "din2_module", "0.95"),
            ("iso2", "iso2_module", "18"),
        ] {
            assert!(
                module_and_profile(&json!({"series":series,field:value})).is_ok(),
                "{series} {value}"
            );
        }
        for (series, field, value) in [
            ("iso", "standard_module", "0.5"),
            ("gost", "standard_module", "0.8"),
            ("din", "standard_module", "18"),
            ("gost1_small", "gost_module", "0.7"),
            ("din1_small", "din_module", "1"),
            ("iso2", "iso2_module", "2"),
            ("gost2", "gost2_module", "20"),
            ("din2", "din2_module", "0.7"),
        ] {
            assert_eq!(
                module_and_profile(&json!({"series":series,field:value}))
                    .unwrap_err()
                    .field,
                field,
                "{series} {value}"
            );
        }
        for value in [0.49, 20.01] {
            assert_eq!(
                module_and_profile(&json!({"series":"custom","custom_module_mm":value}))
                    .unwrap_err()
                    .field,
                "custom_module_mm"
            );
        }
    }

    #[test]
    fn manifest_options_match_the_shared_catalog() {
        let manifest: Value = serde_json::from_str(include_str!("../package/plugin.json")).unwrap();
        let entries = manifest["runtime"]["entries"].as_array().unwrap();
        let props = |name: &str| {
            &entries.iter().find(|e| e["name"] == name).unwrap()["input_schema"]["properties"]
        };
        let spur = props("spur");
        let rack = props("rack-pinion");
        let def_for = |field: &str| {
            let reference = spur[field]["$ref"]
                .as_str()
                .expect("catalog field must refer to a shared definition");
            assert_eq!(rack[field], spur[field], "shared field {field}");
            manifest
                .pointer(reference.strip_prefix('#').unwrap())
                .expect("catalog reference must resolve")
        };
        let series: Vec<&str> = def_for("series")["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["const"].as_str().unwrap())
            .collect();
        let mut expected: Vec<&str> = MODULE_ROWS.iter().map(|row| row.series).collect();
        expected.push("custom");
        assert_eq!(series, expected);
        let shared_visibility = json!({"any":[
            {"field":"series","eq":"iso"},
            {"field":"series","eq":"gost"},
            {"field":"series","eq":"din"}
        ]});
        for row in MODULE_ROWS {
            let def = def_for(row.field);
            assert_eq!(def["default"].as_str().unwrap(), row.default, "{}", row.field);
            let visibility = if row.field == "standard_module" {
                shared_visibility.clone()
            } else {
                json!({"field":"series","eq":row.series})
            };
            assert_eq!(def["x-solidcraft-visible-when"], visibility, "{}", row.field);
            let options: Vec<f64> = def["enum"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_str().unwrap().parse().unwrap())
                .collect();
            assert_eq!(options, row.modules, "{}", row.field);
        }
        assert_eq!(
            def_for("custom_module_mm")["minimum"].as_f64().unwrap(),
            MIN_MODULE_MM
        );
        assert_eq!(
            def_for("custom_module_mm")["maximum"].as_f64().unwrap(),
            MAX_MODULE_MM
        );
        let profiles: Vec<&str> = def_for("profile")["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["const"].as_str().unwrap())
            .collect();
        assert_eq!(
            profiles,
            ["iso53", "gost13755", "project25full", "project20stub", "custom"]
        );
    }
}
