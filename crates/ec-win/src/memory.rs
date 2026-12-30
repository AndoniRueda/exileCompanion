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

/// Memoria privada comprometida de otro proceso (MB), p. ej. el motor de PoB2 (spec 007, SC-006).
#[must_use]
pub fn process_private_mb(pid: u32) -> Option<f64> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: solo pide leer contadores; el handle se cierra antes de salir.
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = u32::try_from(std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>()).ok()?;
    // SAFETY: `c` es local y del tamaño indicado; la API acepta la versión EX con ese tamaño.
    let ok = unsafe {
        GetProcessMemoryInfo(
            h,
            std::ptr::from_mut(&mut c).cast::<PROCESS_MEMORY_COUNTERS>(),
            size,
        )
    }
    .is_ok();
    // SAFETY: `h` viene de OpenProcess.
    let _ = unsafe { CloseHandle(h) };
    #[allow(clippy::cast_precision_loss)]
    ok.then_some(c.PrivateUsage as f64 / (1024.0 * 1024.0))
}
