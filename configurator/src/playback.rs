//! Bounded, transactional request for the optional desktop motion helper.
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
            let v: Value = serde_json::from_str(raw).map_err(|_| error("Повреждён запрос плеера."))?;
            if v["schema"].as_u64() != Some(1) || !v["document_id"].is_string()
                || v["study"].as_u64().is_none() || v["name"] != NAME
                || !matches!(v["origin"].as_str(), Some("attached" | "button")) {
                return Err(error("Повреждён запрос плеера."));
            }
            v["seq"].as_u64().filter(|n| *n > 0).and_then(|n| n.checked_add(1))
                .ok_or_else(|| error("Недопустимый номер запроса плеера."))
        }
    }
}

pub(crate) fn request(study: u64, origin: &str) -> Result<u64, PluginError> {
    let document_id = design_token()?["document_id"].as_str().filter(|s| !s.is_empty() && s.len() <= 128)
        .ok_or_else(|| error("Нет идентификатора документа."))?.to_owned();
    let old = user_storage::get(KEY)?;
    let seq = next(old.as_deref())?;
    user_storage::set(KEY, &json!({"schema":1,"seq":seq,"document_id":document_id,
        "study":study,"name":NAME,"origin":origin}).to_string())?;
    Ok(seq)
}

pub(crate) fn open() -> Result<String, PluginError> {
    if preview::active()? { return Err(error("Плеер недоступен в предварительном просмотре.")); }
    let stored = host("storage.get", json!({}))?;
    let doc = &stored["document"];
    let study = doc["motion_study"]["study"].as_u64()
        .filter(|_| doc["build_mode"] == "attached" && doc["motion_study"]["name"] == NAME)
        .ok_or_else(|| error("В документе нет привязанного исследования GearLab motion."))?;
    let list = host("motion.list", json!({}))?;
    let studies = list["studies"].as_array().ok_or_else(|| error("Не удалось проверить исследования."))?;
    if studies.iter().filter(|s| s["id"].as_u64() == Some(study) && s["name"] == NAME).count() != 1 {
        return Err(error("Исследование удалено или устарело."));
    }
    let seq = request(study, "button")?;
    Ok(json!({"request_seq":seq,"message":"Запрос отправлен. Если помощник не установлен, откройте GearLab motion вручную в Motion Study и нажмите Play."}).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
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
