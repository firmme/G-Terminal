Winit 0.30.13, exact crates.io package, Apache-2.0.
Local Windows-only fix: keep fullscreen client bounds separate from maximized work area, save original WINDOWPLACEMENT before the transition, preserve maximized state and avoid intermediate ShowWindow restore/maximize. Other platform implementations are unchanged.
