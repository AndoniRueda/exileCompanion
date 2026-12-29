//! Atajos globales (T027, FR-005/FR-006, research.md R3).
//!
//! Se registran con `RegisterHotKey` **solo mientras `PoE2` está en primer plano** y se desregistran al
//! perderlo, para que fuera del juego las teclas lleguen a las demás aplicaciones. `MOD_NOREPEAT`
//! (valor por defecto de `HotKey::new`) garantiza una sola acción por pulsación.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use ec_core::events::{ActionId, AppEvent, EventSender};
use ec_core::hotkeys::{Chord, Key};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

pub struct Hotkeys {
    manager: GlobalHotKeyManager,
    map: Arc<Mutex<HashMap<u32, ActionId>>>,
    bindings: Vec<(HotKey, ActionId, Chord)>,
    active: bool,
    /// Esc temporal mientras el panel del price check está abierto (spec 003 FR-009).
    escape: Option<HotKey>,
    escape_action: Option<ActionId>,
    /// Atajos que Windows rechazó (los tiene otra aplicación).
    pub failed: Vec<String>,
}

impl Hotkeys {
    /// Debe llamarse en el hilo de la UI (el gestor usa una ventana oculta de ese hilo).
    pub fn new(tx: EventSender) -> Result<Self, String> {
        let manager = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
        let map: Arc<Mutex<HashMap<u32, ActionId>>> = Arc::default();
        let lookup = map.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.state() == HotKeyState::Pressed
                && let Some(action) = lookup.lock().ok().and_then(|m| m.get(&e.id()).copied())
            {
                tx.send(AppEvent::Action(action));
            }
        }));
        Ok(Self {
            manager,
            map,
            bindings: Vec::new(),
            active: false,
            escape: None,
            escape_action: None,
            failed: Vec::new(),
        })
    }

    /// Sustituye las asignaciones. Si los atajos están activos, se re-registran.
    pub fn set_bindings(&mut self, binds: &[(ActionId, Chord)]) {
        let was_active = self.active;
        self.set_active(false);
        self.bindings = binds.iter().map(|(a, c)| (to_hotkey(c), *a, *c)).collect();
        if let Ok(mut m) = self.map.lock() {
            m.clear();
            m.extend(self.bindings.iter().map(|(hk, a, _)| (hk.id(), *a)));
            // El Esc temporal sigue registrado: que no pierda su acción al reasignar los atajos.
            if let (Some(hk), Some(action)) = (self.escape, self.escape_action) {
                m.insert(hk.id(), action);
            }
        }
        self.set_active(was_active);
    }

    /// Registra (`true`) o libera (`false`) `Esc` como atajo de `action`. Mientras está registrado, ese Esc no
    /// llega al juego (cierra el panel en lugar de abrir el menú del juego).
    pub fn set_escape(&mut self, on: bool, action: ActionId) {
        match (on, self.escape) {
            (true, None) => {
                let hk = HotKey::new(None, Code::Escape);
                match self.manager.register(hk) {
                    Ok(()) => {
                        if let Ok(mut m) = self.map.lock() {
                            m.insert(hk.id(), action);
                        }
                        self.escape = Some(hk);
                        self.escape_action = Some(action);
                    }
                    Err(e) => tracing::warn!(%e, "no se pudo registrar Esc"),
                }
            }
            (false, Some(hk)) => {
                let _ = self.manager.unregister(hk);
                if let Ok(mut m) = self.map.lock() {
                    m.remove(&hk.id());
                }
                self.escape = None;
                self.escape_action = None;
            }
            // Ya registrado para otra ventana: solo cambia a qué acción va.
            (true, Some(hk)) if self.escape_action != Some(action) => {
                if let Ok(mut m) = self.map.lock() {
                    m.insert(hk.id(), action);
                }
                self.escape_action = Some(action);
            }
            _ => {}
        }
    }

    /// Registra (`true`) o desregistra (`false`) todos los atajos.
    pub fn set_active(&mut self, on: bool) {
        if on == self.active {
            return;
        }
        self.active = on;
        if on {
            self.failed.clear();
            for (hk, action, chord) in &self.bindings {
                if let Err(e) = self.manager.register(*hk) {
                    tracing::warn!(action = action.0, %chord, %e, "no se pudo registrar el atajo");
                    self.failed.push(format!("{chord} ({}): {e}", action.0));
                }
            }
        } else {
            for (hk, _, _) in &self.bindings {
                let _ = self.manager.unregister(*hk);
            }
        }
        tracing::debug!(on, "atajos");
    }
}

fn to_hotkey(c: &Chord) -> HotKey {
    let mut mods = Modifiers::empty();
    if c.ctrl {
        mods |= Modifiers::CONTROL;
    }
    if c.alt {
        mods |= Modifiers::ALT;
    }
    if c.shift {
        mods |= Modifiers::SHIFT;
    }
    HotKey::new(Some(mods), code(c.key))
}

fn code(k: Key) -> Code {
    const LETTERS: [Code; 26] = [
        Code::KeyA,
        Code::KeyB,
        Code::KeyC,
        Code::KeyD,
        Code::KeyE,
        Code::KeyF,
        Code::KeyG,
        Code::KeyH,
        Code::KeyI,
        Code::KeyJ,
        Code::KeyK,
        Code::KeyL,
        Code::KeyM,
        Code::KeyN,
        Code::KeyO,
        Code::KeyP,
        Code::KeyQ,
        Code::KeyR,
        Code::KeyS,
        Code::KeyT,
        Code::KeyU,
        Code::KeyV,
        Code::KeyW,
        Code::KeyX,
        Code::KeyY,
        Code::KeyZ,
    ];
    const DIGITS: [Code; 10] = [
        Code::Digit0,
        Code::Digit1,
        Code::Digit2,
        Code::Digit3,
        Code::Digit4,
        Code::Digit5,
        Code::Digit6,
        Code::Digit7,
        Code::Digit8,
        Code::Digit9,
    ];
    const FKEYS: [Code; 24] = [
        Code::F1,
        Code::F2,
        Code::F3,
        Code::F4,
        Code::F5,
        Code::F6,
        Code::F7,
        Code::F8,
        Code::F9,
        Code::F10,
        Code::F11,
        Code::F12,
        Code::F13,
        Code::F14,
        Code::F15,
        Code::F16,
        Code::F17,
        Code::F18,
        Code::F19,
        Code::F20,
        Code::F21,
        Code::F22,
        Code::F23,
        Code::F24,
    ];
    match k {
        Key::Letter(c) => LETTERS[(c as u8).saturating_sub(b'A').min(25) as usize],
        Key::Digit(d) => DIGITS[usize::from(d.min(9))],
        Key::F(n) => FKEYS[usize::from(n.clamp(1, 24) - 1)],
        Key::Space => Code::Space,
        Key::Tab => Code::Tab,
        Key::Backquote => Code::Backquote,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_codes() {
        assert_eq!(code(Key::Letter('A')), Code::KeyA);
        assert_eq!(code(Key::Letter('Z')), Code::KeyZ);
        assert_eq!(code(Key::Digit(7)), Code::Digit7);
        assert_eq!(code(Key::F(24)), Code::F24);
        let hk = to_hotkey(&"Alt+Shift+O".parse().unwrap());
        assert_eq!(
            hk,
            HotKey::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::KeyO)
        );
    }
}
