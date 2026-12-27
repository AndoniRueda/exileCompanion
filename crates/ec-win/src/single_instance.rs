//! Una sola instancia (FR-018, research.md R6).
//!
//! Mutex con nombre para detectar la instancia primaria y evento con nombre para que una segunda
//! instancia pida a la primera que muestre su ventana. Sin sockets ni polling.

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForSingleObject,
};
use windows::core::{PCWSTR, w};

const MUTEX_NAME: PCWSTR = w!("Local\\exileCompanion.singleton");
const SHOW_EVENT_NAME: PCWSTR = w!("Local\\exileCompanion.show");

/// Handle propio que se cierra al soltarlo.
struct OwnedHandle(HANDLE);

// SAFETY: un HANDLE de kernel es un identificador opaco válido desde cualquier hilo del proceso.
unsafe impl Send for OwnedHandle {}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: el handle se obtuvo de CreateMutexW/CreateEventW y solo se cierra aquí, una vez.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Instancia primaria: conserva el mutex mientras viva.
pub struct Primary {
    _mutex: OwnedHandle,
    show_event: OwnedHandle,
}

pub enum Instance {
    Primary(Primary),
    /// Ya había otra instancia; se le ha pedido que se muestre.
    Secondary,
}

/// Intenta ser la instancia primaria. Si ya existe otra, le envía la señal de "mostrar" y devuelve `Secondary`.
pub fn acquire() -> windows::core::Result<Instance> {
    // SAFETY: llamadas Win32 con nombres constantes terminados en NUL; los handles devueltos se envuelven en OwnedHandle.
    unsafe {
        let mutex = CreateMutexW(None, false, MUTEX_NAME)?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _mutex = OwnedHandle(mutex);
            if let Ok(ev) = OpenEventW(EVENT_MODIFY_STATE, false, SHOW_EVENT_NAME) {
                let ev = OwnedHandle(ev);
                SetEvent(ev.0)?;
            }
            return Ok(Instance::Secondary);
        }
        let mutex = OwnedHandle(mutex);
        let show_event = OwnedHandle(CreateEventW(None, false, false, SHOW_EVENT_NAME)?);
        Ok(Instance::Primary(Primary {
            _mutex: mutex,
            show_event,
        }))
    }
}

impl Primary {
    /// Lanza un hilo bloqueado en el evento; llama a `on_show` cada vez que otra instancia lo señala.
    /// Devuelve el guard del mutex, que debe vivir hasta el final del proceso.
    pub fn listen(self, on_show: impl Fn() + Send + 'static) -> impl Send {
        let Primary {
            _mutex: mutex,
            show_event,
        } = self;
        std::thread::Builder::new()
            .name("single-instance".into())
            .spawn(move || {
                let show_event = show_event; // captura el wrapper completo (Send), no el campo
                loop {
                    // SAFETY: show_event es un handle de evento válido y propiedad de este hilo.
                    let r = unsafe { WaitForSingleObject(show_event.0, INFINITE) };
                    if r != WAIT_OBJECT_0 {
                        tracing::warn!(?r, "espera del evento de instancia única terminada");
                        break;
                    }
                    on_show();
                }
            })
            .expect("no se pudo crear el hilo single-instance");
        mutex
    }
}
