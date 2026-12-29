//! Devolver a Windows la memoria que la app no está usando (presupuesto de RAM en reposo, constitución).
//!
//! Tras usar el price check quedan reservados búferes de las ventanas OpenGL y memoria del montón que en
//! reposo nadie toca. Recortar el conjunto de trabajo los pasa a la lista de espera de Windows (otras
//! aplicaciones pueden usar esa RAM); si la app los vuelve a necesitar, se recuperan al momento.

use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};

/// Recorta el conjunto de trabajo del proceso. Se llama solo en reposo y una vez por periodo de reposo.
pub fn trim_working_set() {
    // SAFETY: pseudo-handle del propio proceso; `usize::MAX` en ambos límites = «recortar» (documentado).
    if let Err(e) = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) } {
        tracing::debug!(%e, "no se pudo recortar la memoria");
    }
}
