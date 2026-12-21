//! The settings in settings.json.

use serde_json::{Map, Value, json};

use crate::error::{Error, Result};
use crate::phone::Format;

type Object = Map<String, Value>;

/// All settings, also unknown ones from the file.
#[derive(Debug, Clone)]
pub struct Settings(Object);

fn defaults() -> Object {
    object(json!({
        "localCountryCode": "",
        "phoneFormatConversion": false,
        "removeSeparators": false,
        "removeSpaces": false,
        "gigaset": {
            "deviceUrl": "",
            "username": "",
            "password": "",
            "showRefreshReminder": true,
        },
    }))
}

fn object(value: Value) -> Object {
    match value {
        Value::Object(object) => object,
        _ => Object::new(),
    }
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Bool(_) => "boolean",
        Value::String(_) => "string",
        Value::Number(_) => "number",
        Value::Null | Value::Array(_) | Value::Object(_) => "object",
    }
}

/// Use the default for everything that is missing or has the wrong type.
fn with_defaults(mut stored: Object, defaults: Object) -> Object {
    for (key, default) in defaults {
        match (stored.get_mut(&key), default) {
            (Some(Value::Object(inner)), Value::Object(default)) => {
                *inner = with_defaults(std::mem::take(inner), default);
            }
            (Some(value), default)
                if type_name(value) == type_name(&default)
                    && !value.is_array()
                    && !value.is_null() => {}
            (_, default) => {
                stored.insert(key, default);
            }
        }
    }
    stored
}

fn check_types(updates: &Object, defaults: &Object, prefix: &str) -> Result<()> {
    for (key, default) in defaults {
        let expected = type_name(default);
        if let Some(value) = updates.get(key)
            && expected != "object"
            && type_name(value) != expected
        {
            return Err(Error::bad_request(format!(
                "{prefix}{key} must be a {expected}"
            )));
        }
    }
    Ok(())
}

/// Check the settings from a request.
pub fn check(updates: &Value) -> Result<&Object> {
    let updates = updates
        .as_object()
        .ok_or_else(|| Error::bad_request("Settings must be a JSON object"))?;
    let defaults = defaults();
    check_types(updates, &defaults, "")?;
    let code = updates.get("localCountryCode").and_then(Value::as_str);
    if let Some(code) = code.filter(|code| !code.is_empty()) {
        let is_valid = code.strip_prefix('+').is_some_and(|digits| {
            (1..=4).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
        });
        if !is_valid {
            return Err(Error::bad_request("localCountryCode must look like +49"));
        }
    }
    if let Some(gigaset) = updates.get("gigaset") {
        let gigaset = gigaset
            .as_object()
            .ok_or_else(|| Error::bad_request("gigaset must be an object"))?;
        let defaults = defaults["gigaset"].as_object().expect("is an object");
        check_types(gigaset, defaults, "gigaset.")?;
    }
    Ok(updates)
}

/// Copy the known settings.
fn copy_known(target: &mut Object, updates: &Object, defaults: &Object) {
    for (key, default) in defaults {
        match (updates.get(key), default) {
            (Some(Value::Object(updates)), Value::Object(defaults)) => {
                if let Some(target) = target.get_mut(key).and_then(Value::as_object_mut) {
                    copy_known(target, updates, defaults);
                }
            }
            (Some(value), _) => {
                target.insert(key.clone(), value.clone());
            }
            (None, _) => {}
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self(defaults())
    }
}

impl Settings {
    pub fn from_stored(stored: Object) -> Self {
        Self(with_defaults(stored, defaults()))
    }

    pub fn stored(&self) -> &Object {
        &self.0
    }

    /// Call `check` for the updates first.
    pub fn update(&mut self, updates: &Object) {
        copy_known(&mut self.0, updates, &defaults());
    }

    fn text(&self, key: &str) -> &str {
        self.0[key].as_str().unwrap_or_default()
    }

    fn is_on(&self, key: &str) -> bool {
        self.0[key].as_bool().unwrap_or_default()
    }

    pub fn is_configured(&self) -> bool {
        !self.text("localCountryCode").is_empty()
    }

    pub fn phone_format(&self) -> Format {
        Format {
            local_country_code: self.text("localCountryCode").to_owned(),
            convert: self.is_on("phoneFormatConversion"),
            remove_separators: self.is_on("removeSeparators"),
            remove_spaces: self.is_on("removeSpaces"),
        }
    }

    pub fn gigaset(&self, key: &str) -> &str {
        self.0["gigaset"][key].as_str().unwrap_or_default()
    }

    pub fn show_refresh_reminder(&self) -> bool {
        self.0["gigaset"]["showRefreshReminder"] != false
    }

    /// For the web interface: without the password.
    pub fn public(&self) -> Object {
        let mut public = self.0.clone();
        if let Some(gigaset) = public["gigaset"].as_object_mut() {
            let password = gigaset.shift_remove("password");
            let has_password = password.is_some_and(|password| password != "");
            gigaset.insert("hasPassword".into(), has_password.into());
        }
        public
    }
}
