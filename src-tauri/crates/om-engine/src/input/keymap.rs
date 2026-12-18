use crate::error::{EngineError, EngineResult};
use std::collections::HashMap;

/// 通用键位表：键名（大小写不敏感）到 Windows 虚拟键码。
/// 另有一层逻辑名别名（如插件自定义的 "dodge" → "SHIFT"），由 Lua 的
/// `om.input.set_keymap` 或宿主偏好设置写入；框架本身不预置任何逻辑键。
#[derive(Clone, Debug)]
pub struct KeyMap {
    keys: HashMap<String, u16>,
    aliases: HashMap<String, String>,
}

impl Default for KeyMap {
    fn default() -> Self {
        let mut keys = HashMap::new();
        for c in b'A'..=b'Z' {
            keys.insert((c as char).to_string(), c as u16);
        }
        for c in b'0'..=b'9' {
            keys.insert((c as char).to_string(), c as u16);
            keys.insert(format!("NUMPAD{}", c as char), 0x60 + (c - b'0') as u16);
        }
        for n in 1..=24u16 {
            keys.insert(format!("F{n}"), 0x6F + n);
        }
        let named: &[(&str, u16)] = &[
            ("SPACE", 0x20),
            ("SHIFT", 0x10),
            ("LSHIFT", 0xA0),
            ("RSHIFT", 0xA1),
            ("CTRL", 0x11),
            ("CONTROL", 0x11),
            ("LCTRL", 0xA2),
            ("RCTRL", 0xA3),
            ("ALT", 0x12),
            ("LALT", 0xA4),
            ("RALT", 0xA5),
            ("ESC", 0x1B),
            ("ESCAPE", 0x1B),
            ("ENTER", 0x0D),
            ("RETURN", 0x0D),
            ("TAB", 0x09),
            ("BACKSPACE", 0x08),
            ("CAPSLOCK", 0x14),
            ("LEFT", 0x25),
            ("UP", 0x26),
            ("RIGHT", 0x27),
            ("DOWN", 0x28),
            ("PAGEUP", 0x21),
            ("PAGEDOWN", 0x22),
            ("END", 0x23),
            ("HOME", 0x24),
            ("INSERT", 0x2D),
            ("DELETE", 0x2E),
            ("MINUS", 0xBD),
            ("EQUALS", 0xBB),
            ("COMMA", 0xBC),
            ("PERIOD", 0xBE),
            ("SLASH", 0xBF),
            ("SEMICOLON", 0xBA),
            ("QUOTE", 0xDE),
            ("LBRACKET", 0xDB),
            ("RBRACKET", 0xDD),
            ("BACKSLASH", 0xDC),
            ("GRAVE", 0xC0),
            ("BACKQUOTE", 0xC0),
        ];
        for (name, vk) in named {
            keys.insert((*name).to_string(), *vk);
        }
        Self {
            keys,
            aliases: HashMap::new(),
        }
    }
}

/// 需要在 lParam 中置扩展键标志的虚拟键。
pub(crate) fn is_extended(vk: u16) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2D | 0x2E | 0xA3 | 0xA5)
}

impl KeyMap {
    /// 解析键名或逻辑名。逻辑名最多展开一层，避免别名循环。
    pub fn resolve(&self, name: &str) -> EngineResult<u16> {
        let upper = name.trim().to_ascii_uppercase();
        let lower = name.trim().to_ascii_lowercase();
        let actual = self
            .aliases
            .get(&lower)
            .map(|v| v.to_ascii_uppercase())
            .unwrap_or(upper);
        self.keys
            .get(&actual)
            .copied()
            .ok_or_else(|| EngineError::validation(format!("未知按键：{name}")))
    }

    /// 设置逻辑名别名；目标键名必须存在。
    pub fn set_alias(&mut self, logical: &str, key: &str) -> EngineResult<()> {
        let logical = logical.trim().to_ascii_lowercase();
        if logical.is_empty() {
            return Err(EngineError::validation("逻辑按键名不能为空"));
        }
        if !self.keys.contains_key(&key.trim().to_ascii_uppercase()) {
            return Err(EngineError::validation(format!("未知按键：{key}")));
        }
        self.aliases.insert(logical, key.trim().to_string());
        Ok(())
    }

    pub fn clear_aliases(&mut self) {
        self.aliases.clear();
    }

    pub fn aliases(&self) -> &HashMap<String, String> {
        &self.aliases
    }
}
