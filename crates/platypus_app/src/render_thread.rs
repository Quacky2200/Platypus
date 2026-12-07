// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The main window's drawing on a render thread (`M11-JOB-09`): the game thread builds a frame
//! (scripts, the registries' sync, the views and draw list as owned data) and hands it with the
//! renderers to one long-lived thread, which encodes, submits and presents it while the game thread
//! goes on with the next frame's scripts. The renderers ([`Drawn`]: the surface, the UI renderer
//! and the world renderer) come back the first time the game thread needs them, as physics does
//! with `asyncSimulation`: uploads, panels, screenshots and resizes wait for the frame being drawn
//! and then run as before, so nothing sees a renderer mid-frame.
//!
//! `PLATYPUS_RENDER_THREAD=0` draws on the game thread instead.

use std::panic::AssertUnwindSafe;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

use platypus_render::Gpu;
use platypus_render::UiRenderer;

use crate::frame_target::FrameTarget;
use crate::lazy_world::LazyWorld;

/// What draws the main window, owned by whichever thread is drawing.
pub(crate) struct Drawn {
    pub(crate) surface: FrameTarget,
    pub(crate) renderer: UiRenderer,
    pub(crate) world: LazyWorld,
}

/// A frame's drawing, run on the render thread (or at once without one).
pub(crate) type Job = Box<dyn FnOnce(&Gpu, &mut Drawn) + Send>;

type Back = std::thread::Result<Drawn>;

/// The renderers, here or away on the render thread drawing a frame.
pub(crate) struct RenderSlot {
    here: Option<Drawn>,
    worker: Option<Worker>,
}

struct Worker {
    to: Option<Sender<(Drawn, Job)>>,
    back: Receiver<Back>,
    away: bool,
    thread: Option<JoinHandle<()>>,
}

/// Whether frames are drawn on a render thread (`PLATYPUS_RENDER_THREAD=0`: no).
pub(crate) fn wanted() -> bool {
    std::env::var("PLATYPUS_RENDER_THREAD").map_or(true, |v| v != "0")
}

/// Another handle on the same device and queue (wgpu's are shared).
fn same_gpu(gpu: &Gpu) -> Gpu {
    Gpu {
        instance: gpu.instance.clone(),
        adapter: gpu.adapter.clone(),
        device: gpu.device.clone(),
        queue: gpu.queue.clone(),
    }
}

impl RenderSlot {
    pub(crate) fn new(drawn: Drawn, gpu: &Gpu, threaded: bool) -> Self {
        let worker = threaded.then(|| {
            let (to, jobs) = channel::<(Drawn, Job)>();
            let (done, back) = channel::<Back>();
            let gpu = same_gpu(gpu);
            let thread = std::thread::Builder::new()
                .name("platypus-render".into())
                .spawn(move || {
                    for (mut drawn, job) in jobs {
                        let ran =
                            std::panic::catch_unwind(AssertUnwindSafe(|| job(&gpu, &mut drawn)));
                        let failed = ran.is_err();
                        // The game thread may be gone (an exit): nothing to give back to.
                        if done.send(ran.map(|()| drawn)).is_err() || failed {
                            break;
                        }
                    }
                })
                .expect("the render thread starts");
            Worker {
                to: Some(to),
                back,
                away: false,
                thread: Some(thread),
            }
        });
        Self {
            here: Some(drawn),
            worker,
        }
    }

    /// The renderers, after the frame being drawn (if one is) is done.
    pub(crate) fn get(&mut self) -> &mut Drawn {
        self.settle();
        self.here
            .as_mut()
            .expect("the renderers come back from every frame")
    }

    /// The renderers if they are here (not drawing a frame on the render thread).
    pub(crate) fn here(&mut self) -> Option<&mut Drawn> {
        if self.worker.as_ref().is_some_and(|w| w.away) {
            return None;
        }
        self.here.as_mut()
    }

    /// Draws a frame: on the render thread, the game thread going on at once, or here.
    pub(crate) fn run(&mut self, gpu: &Gpu, job: Job) {
        self.settle();
        match (&mut self.worker, self.here.take()) {
            (Some(w), Some(drawn)) => {
                if let Some(to) = &w.to
                    && to.send((drawn, job)).is_ok()
                {
                    w.away = true;
                }
            }
            (None, Some(mut drawn)) => {
                job(gpu, &mut drawn);
                self.here = Some(drawn);
            }
            (_, None) => {}
        }
    }

    /// Waits for the frame being drawn and takes the renderers back. A panic while drawing goes
    /// on here, as it would have on the game thread.
    fn settle(&mut self) {
        let Some(w) = &mut self.worker else {
            return;
        };
        if !w.away {
            return;
        }
        w.away = false;
        match w.back.recv() {
            Ok(Ok(drawn)) => self.here = Some(drawn),
            Ok(Err(panic)) => std::panic::resume_unwind(panic),
            Err(_) => panic!("the render thread stopped"),
        }
    }
}

impl Drop for RenderSlot {
    fn drop(&mut self) {
        if let Some(w) = &mut self.worker {
            // The last frame finishes; closing the queue ends the thread.
            if w.away {
                let _ = w.back.recv();
            }
            w.to = None;
            if let Some(t) = w.thread.take() {
                let _ = t.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // M11-JOB-09
    #[test]
    fn frames_run_on_the_render_thread_in_order_and_the_renderers_come_back() {
        let gpu = platypus_render::testing::shared_gpu();
        let gpu = &*gpu;
        let drawn = Drawn {
            surface: FrameTarget::offscreen(gpu, 8, 8),
            renderer: UiRenderer::new(gpu),
            world: LazyWorld::new(gpu, false),
        };
        let mut slot = RenderSlot::new(drawn, gpu, true);
        let (tx, rx) = channel();
        let game_thread = std::thread::current().id();
        for i in 0..3 {
            let tx = tx.clone();
            slot.run(
                gpu,
                Box::new(move |_, d: &mut Drawn| {
                    assert_ne!(std::thread::current().id(), game_thread);
                    tx.send((i, d.surface.size())).unwrap();
                }),
            );
        }
        // Back for the game thread: every frame was drawn, in order.
        assert_eq!(slot.get().surface.size(), (8, 8));
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [(0, (8, 8)), (1, (8, 8)), (2, (8, 8))]
        );
        // Without the thread the frame runs at once, here.
        let mut here = RenderSlot::new(
            Drawn {
                surface: FrameTarget::offscreen(gpu, 4, 4),
                renderer: UiRenderer::new(gpu),
                world: LazyWorld::new(gpu, false),
            },
            gpu,
            false,
        );
        here.run(
            gpu,
            Box::new(move |_, _| assert_eq!(std::thread::current().id(), game_thread)),
        );
        assert_eq!(here.get().surface.size(), (4, 4));
    }
}
