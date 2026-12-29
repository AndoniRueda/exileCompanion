//! Envío de la combinación de copia del price check y posición del cursor (spec 003 FR-002,
//! contracts/win-input.md).
//!
//! `send_chord` es **el único punto del proyecto que envía teclas** (constitución I: una acción por
//! pulsación). La auditoría comprueba que `SendInput` no aparece en ningún otro fichero.

use ec_core::hotkeys::{Chord, Key};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    SendInput, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

fn vk_of(key: Key) -> Option<u16> {
    Some(match key {
        Key::Letter(c) if c.is_ascii_uppercase() => c as u16,
        Key::Digit(d) if d <= 9 => u16::from(b'0' + d),
        Key::F(n) if (1..=24).contains(&n) => 0x70 + u16::from(n - 1),
        Key::Space => 0x20,
        Key::Tab => 0x09,
        Key::Backquote => 0xC0,
        _ => return None,
    })
}

fn held(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: GetAsyncKeyState solo consulta el estado de una tecla; no tiene precondiciones.
    #[allow(clippy::cast_sign_loss)]
    let state = unsafe { GetAsyncKeyState(i32::from(vk.0)) } as u16;
    state & 0x8000 != 0
}

fn key(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Secuencia de teclas que produce exactamente `chord`, partiendo de los modificadores que el usuario
/// mantiene pulsados (`held = [ctrl, alt, shift]`), y que deja el teclado como estaba.
#[must_use]
pub fn sequence(chord: &Chord, held: [bool; 3]) -> Option<Vec<(u16, bool)>> {
    let main = vk_of(chord.key)?;
    let mods = [
        (VK_CONTROL.0, chord.ctrl),
        (VK_MENU.0, chord.alt),
        (VK_SHIFT.0, chord.shift),
    ];
    let mut seq = Vec::new();
    // 1. Soltar lo que sobra y, después, pulsar lo que falta (nunca se combinan con lo que sobra).
    for (i, (vk, want)) in mods.iter().enumerate() {
        if held[i] && !want {
            seq.push((*vk, true));
        }
    }
    for (i, (vk, want)) in mods.iter().enumerate() {
        if !held[i] && *want {
            seq.push((*vk, false));
        }
    }
    // 2. La tecla principal.
    seq.push((main, false));
    seq.push((main, true));
    // 3. Dejar los modificadores como los tiene el usuario.
    for (i, (vk, want)) in mods.iter().enumerate().rev() {
        if !held[i] && *want {
            seq.push((*vk, true));
        }
    }
    for (i, (vk, want)) in mods.iter().enumerate() {
        if held[i] && !want {
            seq.push((*vk, false));
        }
    }
    Some(seq)
}

/// Envía `chord` al sistema con **una sola** llamada a `SendInput` (atómica: no se intercala con
/// otras teclas). Solo debe llamarse con `PoE2` en primer plano, tras una pulsación del usuario.
pub fn send_chord(chord: &Chord) -> Result<(), String> {
    let now = [held(VK_CONTROL), held(VK_MENU), held(VK_SHIFT)];
    let seq = sequence(chord, now).ok_or_else(|| format!("tecla no soportada: {chord}"))?;
    let inputs: Vec<INPUT> = seq.into_iter().map(|(vk, up)| key(vk, up)).collect();
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    let size = std::mem::size_of::<INPUT>() as i32;
    // SAFETY: `inputs` es un slice válido de estructuras INPUT de teclado inicializadas y `size` es su tamaño.
    let sent = unsafe { SendInput(&inputs, size) };
    if sent as usize == inputs.len() {
        Ok(())
    } else {
        Err(format!("SendInput envió {sent} de {} eventos", inputs.len()))
    }
}

/// Posición del cursor en píxeles de pantalla.
#[must_use]
pub fn cursor_pos() -> Option<(i32, i32)> {
    let mut p = POINT::default();
    // SAFETY: `p` es un POINT válido en la pila durante la llamada.
    unsafe { GetCursorPos(&raw mut p) }.ok()?;
    Some((p.x, p.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: u16 = 0x11;
    const ALT: u16 = 0x12;
    const C: u16 = b'C' as u16;

    #[test]
    fn advanced_copy_with_alt_held_keeps_alt() {
        let chord = Chord::new(true, true, false, Key::Letter('C'));
        // El usuario tiene Alt pulsado (atajo Alt+D): solo hay que añadir Ctrl.
        let seq = sequence(&chord, [false, true, false]).unwrap();
        assert_eq!(seq, vec![(CTRL, false), (C, false), (C, true), (CTRL, true)]);
    }

    #[test]
    fn plain_copy_with_alt_held_releases_and_restores_alt() {
        let chord = Chord::new(true, false, false, Key::Letter('C'));
        let seq = sequence(&chord, [false, true, false]).unwrap();
        assert_eq!(
            seq,
            vec![
                (ALT, true),
                (CTRL, false),
                (C, false),
                (C, true),
                (CTRL, true),
                (ALT, false)
            ]
        );
    }

    #[test]
    fn nothing_held() {
        let chord = Chord::new(true, true, false, Key::Letter('C'));
        let seq = sequence(&chord, [false, false, false]).unwrap();
        assert_eq!(
            seq,
            vec![
                (CTRL, false),
                (ALT, false),
                (C, false),
                (C, true),
                (ALT, true),
                (CTRL, true)
            ]
        );
    }
}
