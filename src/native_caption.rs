//! Native hit testing for the actual blank title strip, not the controls.
//! Windows starts the move loop from the original press, independent of a UI frame.
use eframe::egui;
use std::{cell::Cell, rc::Rc};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    Graphics::Gdi::ScreenToClient,
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const SUBCLASS_ID: usize = 0x47544341;

struct State {
    rect: Cell<Option<[i32; 4]>>,
    moving: Cell<bool>,
    attached: Cell<bool>,
    ctx: egui::Context,
}
pub(crate) struct Caption {
    hwnd: HWND,
    state: Rc<State>,
}
impl Caption {
    pub(crate) fn new(hwnd: HWND, ctx: &egui::Context) -> Option<Self> {
        let state = Rc::new(State {
            rect: Cell::new(None),
            moving: Cell::new(false),
            attached: Cell::new(false),
            ctx: ctx.clone(),
        });
        let ptr = Rc::as_ptr(&state) as usize;
        if !unsafe { SetWindowSubclass(hwnd, Some(callback), SUBCLASS_ID, ptr) }.as_bool() {
            return None;
        }
        state.attached.set(true);
        Some(Self { hwnd, state })
    }
    pub(crate) fn region(&self, rect: Option<egui::Rect>, scale: f32) {
        self.state
            .rect
            .set(rect.filter(|r| r.is_positive()).map(|r| {
                [
                    (r.left() * scale).ceil() as i32,
                    (r.top() * scale).ceil() as i32,
                    (r.right() * scale).floor() as i32,
                    (r.bottom() * scale).floor() as i32,
                ]
            }));
    }
    pub(crate) fn moving(&self) -> bool {
        self.state.moving.get()
    }
}
impl Drop for Caption {
    fn drop(&mut self) {
        if self.state.attached.replace(false) {
            unsafe {
                let _ = RemoveWindowSubclass(self.hwnd, Some(callback), SUBCLASS_ID);
            }
        }
    }
}
unsafe extern "system" fn callback(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    // DefSubclassProc can enter a nested loop and destroy the owning window.
    // Keep this frame's state alive independently of App's ownership.
    let state = unsafe {
        let ptr = data as *const State;
        Rc::increment_strong_count(ptr);
        Rc::from_raw(ptr)
    };
    match msg {
        WM_ENTERSIZEMOVE | WM_MOVING => state.moving.set(true),
        WM_SIZING => state.moving.set(false),
        WM_EXITSIZEMOVE => {
            state.moving.set(false);
            state.ctx.request_repaint();
        }
        WM_SIZE | WM_DPICHANGED => state.rect.set(None),
        WM_NCDESTROY => {
            state.attached.set(false);
            state.rect.set(None);
            state.moving.set(false);
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(callback), id);
            }
        }
        WM_NCHITTEST => {
            let result = unsafe { DefSubclassProc(hwnd, msg, w, l) };
            if result.0 == HTCLIENT as isize
                && let Some([x0, y0, x1, y1]) = state.rect.get()
            {
                let mut pt = POINT {
                    x: (l.0 as u16 as i16) as i32,
                    y: ((l.0 >> 16) as u16 as i16) as i32,
                };
                if unsafe { ScreenToClient(hwnd, &mut pt) }.as_bool()
                    && pt.x >= x0
                    && pt.x < x1
                    && pt.y >= y0
                    && pt.y < y1
                {
                    return LRESULT(HTCAPTION as isize);
                }
            }
            return result;
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, w, l) }
}
