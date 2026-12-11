use std::cell::Cell;

use serde_json::{Value, json};

use crate::craft::plugin::{forms, user_storage};
use crate::{PluginError, field, guidance, invalid, preview, reference, workflow};

const SETTINGS: &str = "gearlab-settings";
const LANGUAGE: &str = "language";
const SYSTEM_LOCALE: &str = "system_locale";
const CENTRAL: &str = "en-central";
const UI_FAMILY: &str = "ui_family";
const PLANETARY: &str = "planetary-draft";
const CYCLOIDAL: &str = "cycloidal-draft";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Lang {
    En,
    Ru,
}

impl Lang {
    fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ru => "ru",
        }
    }

    fn text<'a>(self, ru: &'a str, en: &'a str) -> &'a str {
        match self {
            Self::En => en,
            Self::Ru => ru,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Preference {
    #[default]
    System,
    Manual(Lang),
}

impl Preference {
    fn parse(value: &Value) -> Option<Self> {
        match value.as_str()? {
            "system" => Some(Self::System),
            "en" => Some(Self::Manual(Lang::En)),
            "ru" => Some(Self::Manual(Lang::Ru)),
            _ => None,
        }
    }

    fn code(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Manual(lang) => lang.code(),
        }
    }
}

#[derive(Default)]
struct Settings {
    preference: Preference,
    system_locale: Option<String>,
}

impl Settings {
    #[cfg(target_arch = "wasm32")]
    fn load() -> Result<Self, PluginError> {
        Ok(Self {
            preference: read_setting(LANGUAGE)?
                .as_ref()
                .and_then(Preference::parse)
                .unwrap_or_default(),
            system_locale: read_setting(SYSTEM_LOCALE)?
                .and_then(|value| value.as_str().and_then(normalize_locale)),
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn load() -> Result<Self, PluginError> {
        Ok(Self {
            preference: Preference::Manual(current()),
            ..Self::default()
        })
    }

    fn system_language(&self) -> Option<Lang> {
        match self.system_locale.as_deref()?.split('-').next()? {
            "ru" => Some(Lang::Ru),
            "en" => Some(Lang::En),
            _ => None,
        }
    }

    fn effective(&self) -> Lang {
        match self.preference {
            Preference::Manual(lang) => lang,
            Preference::System => self.system_language().unwrap_or(Lang::En),
        }
    }

    fn fallback(&self) -> Option<&'static str> {
        if self.preference != Preference::System {
            return None;
        }
        match self.system_locale.as_deref() {
            None | Some("und") => Some("no_system_locale"),
            Some(_) if self.system_language().is_none() => Some("unsupported_system_locale"),
            Some(_) => None,
        }
    }

    fn status(&self) -> String {
        match (self.effective(), self.preference, self.fallback()) {
            (Lang::Ru, Preference::Manual(_), _) => "Язык интерфейса: русский (выбран вручную).".into(),
            (Lang::En, Preference::Manual(_), _) => "Interface language: English (manual choice).".into(),
            (_, _, Some("no_system_locale")) => {
                "Interface language: English fallback. The locale helper supplied no system language.".into()
            }
            (_, _, Some("unsupported_system_locale")) => format!(
                "Interface language: English fallback. System locale {} is unsupported.",
                self.system_locale.as_deref().unwrap_or_default()
            ),
            (Lang::Ru, _, _) => format!("Язык интерфейса: русский (система, {}).", self.system_locale.as_deref().unwrap_or_default()),
            (Lang::En, _, _) => format!("Interface language: English (system, {}).", self.system_locale.as_deref().unwrap_or_default()),
        }
    }

    fn result(&self) -> Value {
        json!({
            "language": self.preference.code(),
            "system_locale": self.system_locale,
            "effective_language": self.effective().code(),
            "fallback": self.fallback(),
            "status": self.status(),
        })
    }
}

#[cfg(target_arch = "wasm32")]
fn read_setting(key: &str) -> Result<Option<Value>, PluginError> {
    user_storage::get(key)?
        .map(|value| {
            serde_json::from_str(&value).map_err(|error| PluginError::Trap(error.to_string()))
        })
        .transpose()
}

fn normalize_locale(raw: &str) -> Option<String> {
    let tag = raw
        .trim()
        .split(['.', '@'])
        .next()?
        .replace('_', "-")
        .to_ascii_lowercase();
    let mut parts = tag.split('-');
    let language = parts.next()?;
    if tag.len() > 63 || language.is_empty() || !language.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    parts
        .all(|part| {
            !part.is_empty() && part.len() <= 8 && part.bytes().all(|b| b.is_ascii_alphanumeric())
        })
        .then_some(tag)
}

thread_local! {
    static INVOCATION_LANG: Cell<Option<Lang>> = const { Cell::new(None) };
}

pub(crate) fn current() -> Lang {
    INVOCATION_LANG
        .with(Cell::get)
        .unwrap_or(if cfg!(target_arch = "wasm32") {
            Lang::En
        } else {
            Lang::Ru
        })
}

fn with_lang<T>(lang: Lang, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<Lang>);
    impl Drop for Restore {
        fn drop(&mut self) {
            INVOCATION_LANG.set(self.0);
        }
    }
    let _restore = Restore(INVOCATION_LANG.replace(Some(lang)));
    f()
}

#[cfg(test)]
pub(crate) fn with_test_lang<T>(lang: Lang, f: impl FnOnce() -> T) -> T {
    with_lang(lang, f)
}

fn settings_fields(values: &Value, mut settings: Settings) -> Value {
    // A user choice must survive the next hook pass (including a help-topic change).
    let saved = settings.preference;
    if let Some(selected) = values.get(LANGUAGE).and_then(Preference::parse) {
        settings.preference = selected;
    }
    let topic = values["help_topic"].as_str().unwrap_or("overview");
    let help = guidance::topic(topic, settings.effective());
    let mut patch = json!({
        // The native string control clips long text to one line. The hint wraps.
        "help_text": {"value": help, "visible": false},
        "help_topic": {"hint": help},
        LANGUAGE: {"hint": settings.status()},
        SYSTEM_LOCALE: {"visible": false},
    });
    if values.get(LANGUAGE).is_none() {
        patch[LANGUAGE]["default"] = json!(saved.code());
    }
    patch
}

fn apply_settings(values: &Value, mut settings: Settings) -> Result<String, PluginError> {
    if preview::active()? {
        return Ok(settings.result().to_string());
    }
    if let Some(raw) = values[SYSTEM_LOCALE]
        .as_str()
        .filter(|raw| !raw.trim().is_empty())
    {
        // The native hook can materialize language even for a locale-only CLI call.
        let tag = normalize_locale(raw).ok_or_else(|| {
            field(invalid(
                SYSTEM_LOCALE,
                settings.effective().text(
                    "Укажите тег локали, например ru-RU или en-US.",
                    "Supply a locale tag such as ru-RU or en-US.",
                ),
            ))
        })?;
        if settings.system_locale.as_deref() != Some(&tag) {
            user_storage::set(SYSTEM_LOCALE, &json!(tag).to_string())?;
            settings.system_locale = Some(tag);
        }
    } else if let Some(value) = values.get(LANGUAGE) {
        let preference = Preference::parse(value).ok_or_else(|| {
            field(invalid(
                LANGUAGE,
                settings.effective().text(
                    "Выберите язык системы, русский или английский.",
                    "Select System, Russian or English.",
                ),
            ))
        })?;
        if preference != settings.preference {
            user_storage::set(LANGUAGE, &json!(preference.code()).to_string())?;
            settings.preference = preference;
        }
    }
    Ok(settings.result().to_string())
}

pub(crate) fn open_family(entry: &str, seed: &Value) -> Result<(), PluginError> {
    if current() == Lang::Ru {
        return forms::open(entry, &seed.to_string());
    }
    let alias = match entry {
        "spur" => "en-spur",
        "bevel-family" => "en-bevel",
        "worm-family" => "en-worm",
        "rack-pinion" => "en-rack",
        PLANETARY | CYCLOIDAL => CENTRAL,
        _ => entry,
    };
    let mut seed = seed.clone();
    if alias == CENTRAL {
        rename_width(entry, &mut seed, "face_width_mm", "disc_width_mm");
        seed[UI_FAMILY] = json!(entry);
    }
    forms::open(alias, &seed.to_string())
}

fn rename_width(entry: &str, values: &mut Value, from: &str, to: &str) {
    if entry == CYCLOIDAL {
        let fields = values.as_object_mut().expect("form fields were checked");
        if let Some(width) = fields.remove(from) {
            fields.insert(to.into(), width);
        }
    }
}

fn canonical(alias: &str, values: &Value) -> Result<&'static str, PluginError> {
    Ok(match alias {
        "en-spur" => "spur",
        "en-bevel" => "bevel-family",
        "en-worm" => "worm-family",
        "en-rack" => "rack-pinion",
        CENTRAL => match values[UI_FAMILY].as_str() {
            Some(PLANETARY) => PLANETARY,
            Some(CYCLOIDAL) => CYCLOIDAL,
            _ => {
                return Err(field(invalid(
                    UI_FAMILY,
                    current().text(
                        "Откройте форму планетарной или циклоидной передачи через меню GearLab.",
                        "Open the planetary or cycloidal form from its GearLab menu command.",
                    ),
                )));
            }
        },
        _ => unreachable!("only aliases use canonical"),
    })
}

fn is_alias(entry: &str) -> bool {
    matches!(
        entry,
        "en-spur" | "en-bevel" | "en-worm" | "en-rack" | CENTRAL
    )
}

fn retain_family_fields(canonical: &str, values: &mut Value) {
    // Keep this small enough for the native dialog hook's fixed fuel budget.
    let active = if canonical == CYCLOIDAL {
        &[
            "bore_radius_mm",
            "eccentricity_mm",
            "output_circle_radius_mm",
            "output_pin_count",
            "output_pin_radius_mm",
            "pin_circle_radius_mm",
            "radial_relief_mm",
            "ring_pins",
            "roller_radius_mm",
            "stator_style",
            "stator_wall_mm",
        ][..]
    } else {
        &[
            "backlash_mm",
            "helix_angle_deg",
            "module_mm",
            "pinion_hand",
            "planet_count",
            "planet_teeth",
            "planetary_tooth_type",
            "sun_teeth",
        ][..]
    };
    values
        .as_object_mut()
        .expect("form fields were checked")
        .retain(|key, _| {
            matches!(
                key.as_str(),
                "face_width_mm"
                    | "build_mode"
                    | "attachment_picks"
                    | "attachment_binding"
                    | "attachment_revision"
                    | "reference_result"
                    | "seat_picks"
                    | "join_selected"
                    | "join_target"
            ) || active.contains(&key.as_str())
        });
}

fn family_input(canonical: &str, values: &mut Value) {
    // The combined form may include the other family's defaults. In particular,
    // only disc_width_mm represents cycloidal width in the English form.
    if canonical == CYCLOIDAL {
        values
            .as_object_mut()
            .expect("form fields were checked")
            .remove("face_width_mm");
    }
    rename_width(canonical, values, "disc_width_mm", "face_width_mm");
    retain_family_fields(canonical, values);
}

fn alias_error(entry: &str, error: PluginError) -> PluginError {
    match error {
        PluginError::InvalidInput(mut failure)
            if entry == CYCLOIDAL && failure.field == "face_width_mm" =>
        {
            failure.field = "disc_width_mm".into();
            PluginError::InvalidInput(failure)
        }
        other => other,
    }
}

pub(super) fn update_fields(
    entry: &str,
    params: &str,
    hook: impl FnOnce(&str, &str) -> Result<String, PluginError>,
) -> Result<String, PluginError> {
    let settings = Settings::load()?;
    with_lang(settings.effective(), || {
        if entry == SETTINGS {
            return Ok(settings_fields(&reference::input(params)?, settings).to_string());
        }
        let mut values = reference::input(params)?;
        let canonical = if is_alias(entry) {
            canonical(entry, &values)?
        } else {
            entry
        };
        let translated_params = if entry == CENTRAL {
            family_input(canonical, &mut values);
            Some(values.to_string())
        } else {
            None
        };
        let raw =
            hook(canonical, translated_params.as_deref().unwrap_or(params)).map_err(|error| {
                if entry == CENTRAL {
                    alias_error(canonical, error)
                } else {
                    error
                }
            })?;
        let mut patch = reference::input(&raw)?;
        if patch["attachment_picks"].get("hint").is_none()
            && let Some(hint) = workflow::binding_feedback(canonical, &values, current())
        {
            patch["attachment_picks"]["hint"] = json!(hint);
        }
        guidance::attachment_fields(canonical, &values, &mut patch);
        if entry == CENTRAL {
            retain_family_fields(canonical, &mut patch);
            rename_width(canonical, &mut patch, "face_width_mm", "disc_width_mm");
            patch[UI_FAMILY] = json!({"visible": false});
        }
        Ok(patch.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoped_language_restores_native_default() {
        assert_eq!(current(), Lang::Ru);
        with_test_lang(Lang::En, || {
            assert_eq!(current(), Lang::En);
            with_test_lang(Lang::Ru, || assert_eq!(current(), Lang::Ru));
            assert_eq!(current(), Lang::En);
        });
        assert_eq!(current(), Lang::Ru);
    }

    #[test]
    fn settings_hook_preserves_explicit_edits_and_reports_system_fallback() {
        let settings = || Settings {
            preference: Preference::Manual(Lang::Ru),
            system_locale: normalize_locale(" de_DE.UTF-8@euro "),
        };
        let first = settings_fields(&json!({}), settings());
        assert_eq!(first[LANGUAGE]["default"], "ru");
        let edited = settings_fields(
            &json!({"language":"system","help_topic":"overview"}),
            settings(),
        );
        assert!(edited[LANGUAGE].get("default").is_none());
        assert!(edited[LANGUAGE]["hint"].as_str().unwrap().contains("de-de"));
        assert_eq!(
            edited["help_text"]["value"],
            guidance::topic("overview", Lang::En)
        );
        assert_eq!(settings().effective(), Lang::Ru);
    }

    #[test]
    fn central_alias_uses_only_the_active_family_and_width() {
        let mut values = json!({
            "ui_family": CYCLOIDAL, "disc_width_mm": 11, "face_width_mm": 40,
            "sun_teeth": 36, "ring_pins": 12, "attachment_binding": "saved",
            "seat_picks": [], "join_selected": true, "join_target": [{"type":"face","body":"Input","index":1}],
        });
        assert_eq!(canonical(CENTRAL, &values).unwrap(), CYCLOIDAL);
        family_input(CYCLOIDAL, &mut values);
        assert_eq!(
            values,
            json!({
                "face_width_mm":11, "ring_pins":12, "attachment_binding":"saved",
                "seat_picks": [], "join_selected": true, "join_target": [{"type":"face","body":"Input","index":1}],
            })
        );
        let error = alias_error(CYCLOIDAL, field(invalid("face_width_mm", "Width error")));
        assert!(
            matches!(error, PluginError::InvalidInput(failure) if failure.field == "disc_width_mm")
        );

        let manifest: Value = serde_json::from_str(include_str!("../package/plugin.json")).unwrap();
        let entries = manifest["runtime"]["entries"].as_array().unwrap();
        for family in [PLANETARY, CYCLOIDAL] {
            let properties = &entries
                .iter()
                .find(|entry| entry["name"] == family)
                .unwrap()["input_schema"]["properties"];
            let mut fields = properties.clone();
            retain_family_fields(family, &mut fields);
            assert_eq!(fields, *properties, "{family}");
        }
    }
}

pub(super) fn execute(
    entry: &str,
    params: &str,
    run: impl FnOnce(&str, &str) -> Result<String, PluginError>,
) -> Result<String, PluginError> {
    let settings = Settings::load()?;
    with_lang(settings.effective(), || {
        if entry == SETTINGS {
            return apply_settings(&reference::input(params)?, settings);
        }
        if !is_alias(entry) && workflow::seat_limit(entry).is_none() {
            return run(entry, params);
        }
        let mut values = reference::input(params)?;
        let canonical = if is_alias(entry) {
            canonical(entry, &values)?
        } else {
            entry
        };
        if entry == CENTRAL {
            family_input(canonical, &mut values);
        }
        if let Some(limit) = workflow::seat_limit(canonical) {
            workflow::seat_count(&values, limit)?;
        }
        let result = run(canonical, &values.to_string());
        if is_alias(entry) {
            result.map_err(|error| alias_error(canonical, error))
        } else {
            result
        }
    })
}
