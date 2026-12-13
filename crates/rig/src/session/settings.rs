//! SteamVR settings, read and written as the user would in SteamVR's settings.

use std::ffi::{c_char, CStr};

use serde_json::{json, Value};

use super::{cstr, f, ptr, Rig};
use crate::command::{SettingKind, SettingValue};

fn checked<T>(value: T, e: u32) -> Result<T, String> {
    if e == 0 {
        Ok(value)
    } else {
        Err(format!("setting error {e}"))
    }
}

impl Rig {
    pub(super) unsafe fn setting(
        &self,
        section: &str,
        key: &str,
        kind: SettingKind,
    ) -> Result<Value, String> {
        let st = self.session()?.settings;
        let (section, key) = (cstr(section)?, cstr(key)?);
        let (section, key) = (ptr(&section), ptr(&key));
        let mut e = 0;
        match kind {
            SettingKind::Float => checked(json!(f!(st, GetFloat)(section, key, &mut e)), e),
            SettingKind::Int => checked(json!(f!(st, GetInt32)(section, key, &mut e)), e),
            SettingKind::Bool => checked(json!(f!(st, GetBool)(section, key, &mut e)), e),
            SettingKind::String => {
                let mut buf = [0 as c_char; 4096];
                f!(st, GetString)(section, key, buf.as_mut_ptr(), buf.len() as u32, &mut e);
                checked(json!(CStr::from_ptr(buf.as_ptr()).to_string_lossy()), e)
            }
        }
    }

    pub(super) unsafe fn set_setting(
        &self,
        section: &str,
        key: &str,
        value: &Value,
        kind: Option<SettingKind>,
    ) -> Result<(), String> {
        let st = self.session()?.settings;
        let value = SettingValue::from_json(value, kind)?;
        let (section, key) = (cstr(section)?, cstr(key)?);
        let (section, key) = (ptr(&section), ptr(&key));
        let mut e = 0;
        match value {
            SettingValue::Float(v) => f!(st, SetFloat)(section, key, v, &mut e),
            SettingValue::Int(v) => f!(st, SetInt32)(section, key, v, &mut e),
            SettingValue::Bool(v) => f!(st, SetBool)(section, key, v, &mut e),
            SettingValue::String(v) => {
                let v = cstr(&v)?;
                f!(st, SetString)(section, key, ptr(&v), &mut e)
            }
        }
        checked((), e)
    }
}
