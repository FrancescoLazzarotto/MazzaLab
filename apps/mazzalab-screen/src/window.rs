//! The window: draws the stage on it, frame after frame.

use std::sync::Arc;
use std::time::{Duration, Instant};

use mazzalab_render::{Compositor, WindowTarget};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Fullscreen, Window, WindowId};

use crate::Args;
use mazzalab_screen::link::Link;
use mazzalab_screen::scene::Scene;

/// Opens the window and runs until it is closed.
pub fn run(args: &Args, link: Link, scene: Scene) -> Result<(), String> {
    let event_loop = EventLoop::new().map_err(|error| error.to_string())?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App {
        args,
        link,
        scene,
        window: None,
        compositor: None,
        error: None,
        started: Instant::now(),
    };
    event_loop
        .run_app(&mut app)
        .map_err(|error| error.to_string())?;
    app.error.map_or(Ok(()), Err)
}

struct App<'a> {
    args: &'a Args,
    link: Link,
    scene: Scene,
    window: Option<Arc<Window>>,
    compositor: Option<Compositor>,
    error: Option<String>,
    started: Instant,
}

impl App<'_> {
    /// The display to open on: the one asked for, else the one the show
    /// gives the stage.
    fn fullscreen(
        &self,
        event_loop: &ActiveEventLoop,
        assigned: Option<&str>,
    ) -> Option<Fullscreen> {
        let name = self.args.screen.as_deref().or(assigned);
        let monitor = name.and_then(|name| {
            event_loop
                .available_monitors()
                .find(|monitor| monitor.name().as_deref() == Some(name))
        });
        (self.args.fullscreen || monitor.is_some()).then_some(Fullscreen::Borderless(monitor))
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = self.window.clone() else {
            return;
        };
        let Some(received) = self.link.latest() else {
            return;
        };
        let state = &received.state;
        let stage = state
            .stages
            .iter()
            .find(|stage| stage.name == self.args.stage);
        let size = stage.map_or((1920, 1080), |stage| (stage.width, stage.height));

        // The window goes to the display the show assigned the first time
        // the show is known.
        if self.compositor.is_none()
            && let Some(fullscreen) =
                self.fullscreen(event_loop, stage.and_then(|s| s.screen.as_deref()))
        {
            window.set_fullscreen(Some(fullscreen));
            window.set_cursor_visible(false);
        }
        if self.compositor.as_ref().map(Compositor::size) != Some(size) {
            // The old surface has to go before another is made on the window.
            self.compositor = None;
            let inner = window.inner_size();
            let target = WindowTarget {
                display: Box::new(event_loop.owned_display_handle()),
                window: window.clone().into(),
                size: (inner.width, inner.height),
            };
            match Compositor::for_window(size.0, size.1, target) {
                Ok(compositor) => self.compositor = Some(compositor),
                Err(error) => {
                    self.error = Some(error.to_string());
                    event_loop.exit();
                    return;
                }
            }
        }

        let now = received.now();
        for cue in self.scene.advance(state, now) {
            self.link.ended(cue);
        }
        for problem in self.scene.take_problems() {
            eprintln!("mazzalab-screen: {problem}");
        }
        let Some(compositor) = self.compositor.as_mut() else {
            return;
        };
        let layers = self.scene.layers(state, now);
        compositor.set_projection(
            stage
                .map(|stage| stage.projection.clone())
                .unwrap_or_default(),
        );
        compositor.draw(&layers, [0.0, 0.0, 0.0, 1.0]);
        if !compositor.present() {
            // Hidden or changing: nothing to wait on, so wait here a little.
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}

impl ApplicationHandler for App<'_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title(format!("MazzaLab — {}", self.args.stage))
            .with_inner_size(LogicalSize::new(960.0, 540.0));
        match event_loop.create_window(attributes) {
            Ok(window) => self.window = Some(Arc::new(window)),
            Err(error) => {
                self.error = Some(error.to_string());
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed
                    && event.logical_key == Key::Named(NamedKey::Escape) =>
            {
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some(compositor) = &mut self.compositor {
                    compositor.resize(size.width, size.height);
                }
            }
            WindowEvent::RedrawRequested => self.frame(event_loop),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self
            .args
            .exit_after
            .is_some_and(|seconds| self.started.elapsed().as_secs_f64() >= seconds)
        {
            event_loop.exit();
            return;
        }
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}
