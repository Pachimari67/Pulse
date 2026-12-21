//! A single bounded stream of sensitivity changes per live receiver session.
//! A slider replaces the not-yet-written value. Each actual USB write is read
//! back, and the worker finishes before the owning capture releases mode 3.
use crate::{model::Result, mouse::Control};
use std::{
    sync::mpsc::{self, Receiver, Sender},
    thread::{self, JoinHandle},
};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};

pub const UPDATED: u32 = WM_APP + 12;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Values {
    pub dpi: u16,
    pub y: u16,
    pub rate: u16,
}
#[derive(Clone, Copy, Debug)]
struct Job {
    seq: u64,
    values: Values,
}
pub struct Report {
    pub seq: u64,
    pub result: Result<Values>,
}
pub struct Live {
    request: Option<Sender<Job>>,
    responses: Receiver<Report>,
    thread: Option<JoinHandle<()>>,
    pub pending: Option<Values>,
    seq: u64,
}
impl Live {
    pub fn start(wnd: HWND, actual: Values) -> Result<Self> {
        let target = wnd as usize;
        Self::spawn(
            move || {
                let mut known = Some(actual);
                let mut link = None;
                move |values| {
                    let result = apply(&mut link, known, values);
                    if result.is_err() {
                        link = None;
                    }
                    known = result.as_ref().ok().copied();
                    result
                }
            },
            target,
        )
    }
    fn spawn<F, A>(make: F, target: usize) -> Result<Self>
    where
        F: FnOnce() -> A + Send + 'static,
        A: FnMut(Values) -> Result<Values>,
    {
        let (tx, rx) = mpsc::channel::<Job>();
        let (out, back) = mpsc::channel::<Report>();
        let thread = thread::Builder::new()
            .name("Pulse DPI".into())
            .spawn(move || {
                let mut write = make();
                while let Ok(mut job) = rx.recv() {
                    for newer in rx.try_iter() {
                        job = newer;
                    }
                    let result = write(job.values);
                    if out
                        .send(Report {
                            seq: job.seq,
                            result,
                        })
                        .is_err()
                    {
                        break;
                    }
                    if target != 0 {
                        unsafe {
                            PostMessageW(target as HWND, UPDATED, 0, 0);
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            request: Some(tx),
            responses: back,
            thread: Some(thread),
            pending: None,
            seq: 0,
        })
    }
    pub fn send(&mut self, v: Values) -> Result<()> {
        if self.pending == Some(v) {
            return Ok(());
        }
        self.seq = self.seq.wrapping_add(1);
        self.request
            .as_ref()
            .ok_or(tr!("Missing DPI channel.", "Нет канала DPI."))?
            .send(Job {
                seq: self.seq,
                values: v,
            })
            .map_err(|_| tr!("DPI channel unavailable.", "Канал DPI недоступен."))?;
        self.pending = Some(v);
        Ok(())
    }
    pub fn receive(&mut self) -> Option<Report> {
        let r = self.responses.try_recv().ok()?;
        if r.seq == self.seq {
            self.pending = None;
        }
        Some(r)
    }
}
impl Drop for Live {
    fn drop(&mut self) {
        self.request = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
fn apply(link: &mut Option<Control>, known: Option<Values>, v: Values) -> Result<Values> {
    if link.is_none() {
        *link = Some(Control::open_for_capture()?);
    }
    let ctl = link
        .as_ref()
        .ok_or(tr!("Mouse unavailable.", "Мышь недоступна."))?;
    let before = match known {
        Some(old) => old,
        None => {
            let (dpi, y) = ctl.axes()?;
            Values {
                dpi,
                y,
                rate: ctl.rate()?,
            }
        }
    };
    if before.dpi != v.dpi || before.y != v.y {
        ctl.set_axes(v.dpi, v.y)?;
    }
    if before.rate != v.rate {
        ctl.set_rate(v.rate)?;
    }
    Ok(v)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn latest_drag_wins_and_shutdown_waits() {
        let (out, read) = mpsc::channel();
        let (release, stop) = mpsc::channel();
        let mut w = Live::spawn(
            move || {
                move |v: Values| {
                    out.send(v.dpi).unwrap();
                    if v.dpi == 100 {
                        stop.recv().unwrap();
                    }
                    Ok(v)
                }
            },
            0,
        )
        .unwrap();
        let set = |dpi| Values {
            dpi,
            y: dpi,
            rate: 1000,
        };
        w.send(set(100)).unwrap();
        assert_eq!(read.recv().unwrap(), 100);
        for i in 2..=140 {
            w.send(set(i * 100)).unwrap();
        }
        w.send(set(2000)).unwrap();
        release.send(()).unwrap();
        drop(w);
        assert_eq!(read.iter().collect::<Vec<_>>(), vec![2000]);
    }
}
