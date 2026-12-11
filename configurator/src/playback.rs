//! Bounded, transactional request for the optional desktop motion helper.
use crate::spur::tr;
use crate::{PluginError, design_token, host, preview};
use crate::craft::plugin::user_storage;
use serde_json::{Value, json};

const KEY: &str = "motion_request_v1";
const NAME: &str = "GearLab motion";
fn error(message: &str) -> PluginError { PluginError::Trap(message.into()) }

fn next(raw: Option<&str>) -> Result<u64, PluginError> {
    match raw {
        None => Ok(1),
        Some(raw) => {
            let corrupt = || error(tr("Повреждён запрос плеера.", "The motion player request is corrupted."));
            let v: Value = serde_json::from_str(raw).map_err(|_| corrupt())?;
            if v["schema"].as_u64() != Some(1) || !v["document_id"].is_string()
                || v["study"].as_u64().is_none() || v["name"] != NAME
                || !matches!(v["origin"].as_str(), Some("attached" | "button")) {
                return Err(corrupt());
            }
            v["seq"].as_u64().filter(|n| *n > 0).and_then(|n| n.checked_add(1))
                .ok_or_else(|| error(tr("Недопустимый номер запроса плеера.", "Invalid player request number.")))
        }
    }
}

pub(crate) fn request(study: u64, origin: &str) -> Result<u64, PluginError> {
    let document_id = design_token()?["document_id"].as_str().filter(|s| !s.is_empty() && s.len() <= 128)
        .ok_or_else(|| error(tr("Нет идентификатора документа.", "No document identifier.")))?.to_owned();
    let old = user_storage::get(KEY)?;
    let seq = next(old.as_deref())?;
    user_storage::set(KEY, &json!({"schema":1,"seq":seq,"document_id":document_id,
        "study":study,"name":NAME,"origin":origin}).to_string())?;
    Ok(seq)
}

pub(crate) fn open() -> Result<String, PluginError> {
    if preview::active()? { return Err(error(tr("Плеер недоступен в предварительном просмотре.", "The player is unavailable in preview."))); }
    let stored = host("storage.get", json!({}))?;
    let doc = &stored["document"];
    let study = doc["motion_study"]["study"].as_u64()
        .filter(|_| doc["build_mode"] == "attached" && doc["motion_study"]["name"] == NAME)
        .ok_or_else(|| error(tr("В документе нет привязанного исследования GearLab motion.", "The document has no attached GearLab motion study.")))?;
    let list = host("motion.list", json!({}))?;
    let studies = list["studies"].as_array().ok_or_else(|| error(tr("Не удалось проверить исследования.", "Could not verify the studies.")))?;
    if studies.iter().filter(|s| s["id"].as_u64() == Some(study) && s["name"] == NAME).count() != 1 {
        return Err(error(tr("Исследование удалено или устарело.", "The study was deleted or is outdated.")));
    }
    let seq = request(study, "button")?;
    let message = tr(
        "Запрос отправлен. Если помощник не установлен, откройте GearLab motion вручную в Motion Study и нажмите Play.",
        "Request sent. If the helper is not installed, open GearLab motion in Motion Study and press Play.",
    );
    Ok(json!({"request_seq":seq,"message":message}).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{i18n::Lang, spur::with_lang};

    #[test]
    fn english_playback_errors_keep_the_existing_sequence_protocol() {
        let receipt = json!({"schema":1,"seq":1,"document_id":"doc","study":2,"name":NAME,"origin":"attached"});
        let raw = receipt.to_string();
        assert_eq!(with_lang(Lang::Ru, || next(Some(&raw))).unwrap(), 2);
        with_lang(Lang::En, || {
            assert_eq!(next(Some(&raw)).unwrap(), 2);
            match next(Some("{}")).unwrap_err() {
                PluginError::Trap(message) => {
                    assert_eq!(message, "The motion player request is corrupted.");
                }
                other => panic!("expected a trap for a corrupted receipt, got {other:?}"),
            }
        });
    }

    #[test] fn sequence_rejects_bad_receipts_and_overflow() {
        assert_eq!(next(None).unwrap(), 1);
        let receipt = json!({"schema":1,"seq":1,"document_id":"doc","study":2,"name":NAME,"origin":"attached"});
        assert_eq!(next(Some(&receipt.to_string())).unwrap(), 2);
        for seq in [json!(0), json!(-1), json!(u64::MAX), json!("1")] {
            let mut bad = receipt.clone(); bad["seq"] = seq;
            assert!(next(Some(&bad.to_string())).is_err());
        }
        assert!(next(Some("{}" )).is_err());
    }
}
