//! Draws layers onto a stage-sized texture.

use bytemuck::{Pod, Zeroable};
use thiserror::Error;
use wgpu::util::DeviceExt;

use mazzalab_core::{ColorTransform, Projection};

use crate::layout::Placement;
use crate::projection::Uniform;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("no graphics adapter: {0}")]
    Adapter(String),
    #[error("graphics device: {0}")]
    Device(String),
    #[error("picture data is {got} bytes, a {width}×{height} picture needs {want}")]
    Size {
        width: u32,
        height: u32,
        got: usize,
        want: usize,
    },
    #[error("the frame could not be read back: {0}")]
    Read(String),
    #[error("the window cannot be drawn on: {0}")]
    Surface(String),
}

/// A picture to draw: 8-bit RGBA, not premultiplied, rows from the top.
#[derive(Debug, Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Picture {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, RenderError> {
        let want = width as usize * height as usize * 4;
        if rgba.len() != want || width == 0 || height == 0 {
            return Err(RenderError::Size {
                width,
                height,
                got: rgba.len(),
                want,
            });
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    /// A picture of one colour.
    pub fn solid(width: u32, height: u32, color: [u8; 4]) -> Self {
        let rgba = color.repeat(width as usize * height as usize);
        Self {
            width,
            height,
            rgba,
        }
    }
}

/// One layer of a frame: a picture, where it goes and how opaque it is.
#[derive(Debug, Clone, Copy)]
pub struct Layer<'a> {
    pub picture: &'a Picture,
    pub placement: Placement,
    /// 0 (clear) to 1.
    pub opacity: f32,
    /// What the layer's colour effects do to its colours.
    pub color: ColorTransform,
    /// How far its picture is blurred: the standard deviation, in stage pixels.
    pub blur: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 2],
    uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    stage: [f32; 2],
    opacity: f32,
    _pad: f32,
    /// The colour transform, a row each: the matrix's row in `xyz`, the offset in `w`.
    color: [[f32; 4]; 3],
    /// The blur's standard deviation as a share of the picture's width and height (`xy`).
    blur: [f32; 4],
}

/// Composes frames of one stage on the GPU.
#[derive(Debug)]
pub struct Compositor {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    target: wgpu::Texture,
    width: u32,
    height: u32,
    adapter: String,
    window: Option<Presenter>,
    projection: Projection,
}

/// A window the stage is shown on.
struct Presenter {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
}

impl std::fmt::Debug for Presenter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Presenter")
            .field("size", &(self.config.width, self.config.height))
            .field("format", &self.config.format)
            .finish_non_exhaustive()
    }
}

/// What a window needs to be drawn on: the display it is on (some
/// platforms need it to open the graphics device) and the window itself.
pub struct WindowTarget {
    pub display: Box<dyn wgpu::wgt::WgpuHasDisplayHandle>,
    pub window: wgpu::SurfaceTarget<'static>,
    /// Its size in pixels.
    pub size: (u32, u32),
}

impl std::fmt::Debug for WindowTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowTarget")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl Compositor {
    /// A compositor for a stage of `width`×`height` pixels. It takes the
    /// best adapter there is, a software one if nothing else.
    pub fn new(width: u32, height: u32) -> Result<Self, RenderError> {
        pollster::block_on(Self::open(width.max(1), height.max(1), None))
    }

    /// A compositor for a stage of `width`×`height` pixels that
    /// [`present`](Self::present) shows on a window.
    pub fn for_window(width: u32, height: u32, target: WindowTarget) -> Result<Self, RenderError> {
        pollster::block_on(Self::open(width.max(1), height.max(1), Some(target)))
    }

    async fn open(
        width: u32,
        height: u32,
        window: Option<WindowTarget>,
    ) -> Result<Self, RenderError> {
        let (descriptor, target) = match window {
            Some(window) => (
                wgpu::InstanceDescriptor::new_with_display_handle(window.display),
                Some((window.window, window.size)),
            ),
            None => (wgpu::InstanceDescriptor::new_without_display_handle(), None),
        };
        let instance = wgpu::Instance::new(descriptor);
        let surface = match target {
            Some((target, size)) => Some((
                instance
                    .create_surface(target)
                    .map_err(|error| RenderError::Surface(error.to_string()))?,
                size,
            )),
            None => None,
        };
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: surface.as_ref().map(|(surface, _)| surface),
                apply_limit_buckets: false,
            })
            .await
            .map_err(|error| RenderError::Adapter(error.to_string()))?;
        let name = adapter.get_info().name;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .map_err(|error| RenderError::Device(error.to_string()))?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("stage"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("layer"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("stage"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("stage"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FORMAT,
                    // Premultiplied "over".
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..wgpu::SamplerDescriptor::default()
        });
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("stage frame"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let window = surface
            .map(|(surface, size)| {
                Presenter::new(&adapter, &device, surface, size, &target, &sampler)
            })
            .transpose()?;
        Ok(Self {
            device,
            queue,
            pipeline,
            layout,
            sampler,
            target,
            width,
            height,
            adapter: name,
            window,
            projection: Projection::default(),
        })
    }

    /// How the stage is put on the output from now on: its corners, the
    /// fade of its edges, an alignment grid.
    pub fn set_projection(&mut self, projection: Projection) {
        if projection == self.projection {
            return;
        }
        self.projection = projection.clone();
        if let Some(window) = &self.window {
            self.queue.write_buffer(
                &window.uniform,
                0,
                bytemuck::bytes_of(&Uniform::new(&projection)),
            );
        }
    }

    /// The stage's frame as the projector would show it, as 8-bit RGBA: for
    /// checking a projection without a window.
    pub fn project(&mut self) -> Result<Vec<u8>, RenderError> {
        let output = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("projected frame"),
            size: wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let uniform = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("projection"),
                contents: bytemuck::bytes_of(&Uniform::new(&self.projection)),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let (pipeline, group) =
            projector(&self.device, FORMAT, &self.target, &self.sampler, &uniform);
        let view = output.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("project"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("project"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.read_back(encoder, &output)
    }

    /// The graphics adapter in use.
    pub fn adapter(&self) -> &str {
        &self.adapter
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Draws `layers`, lowest first, over `clear` (not premultiplied), and
    /// returns the frame as 8-bit RGBA, rows from the top.
    pub fn render(
        &mut self,
        layers: &[Layer<'_>],
        clear: [f32; 4],
    ) -> Result<Vec<u8>, RenderError> {
        let encoder = self.draw_layers(layers, clear);
        self.read_back(encoder, &self.target)
    }

    /// Draws `layers`, lowest first, over `clear` (not premultiplied), on
    /// the stage's frame, which [`present`](Self::present) then shows.
    pub fn draw(&mut self, layers: &[Layer<'_>], clear: [f32; 4]) {
        let encoder = self.draw_layers(layers, clear);
        self.queue.submit([encoder.finish()]);
    }

    fn draw_layers(&self, layers: &[Layer<'_>], clear: [f32; 4]) -> wgpu::CommandEncoder {
        let view = self
            .target
            .create_view(&wgpu::TextureViewDescriptor::default());
        let prepared: Vec<(wgpu::Buffer, wgpu::Buffer, wgpu::BindGroup)> =
            layers.iter().map(|layer| self.prepare(layer)).collect();

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        {
            let alpha = f64::from(clear[3]);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("stage"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(clear[0]) * alpha,
                            g: f64::from(clear[1]) * alpha,
                            b: f64::from(clear[2]) * alpha,
                            a: alpha,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            for (vertices, indices, group) in &prepared {
                pass.set_bind_group(0, group, &[]);
                pass.set_vertex_buffer(0, vertices.slice(..));
                pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint16);
                pass.draw_indexed(0..6, 0, 0..1);
            }
        }
        encoder
    }

    fn read_back(
        &self,
        mut encoder: wgpu::CommandEncoder,
        texture: &wgpu::Texture,
    ) -> Result<Vec<u8>, RenderError> {
        // Rows in a copy are padded to a multiple of 256 bytes.
        let row = self.width * 4;
        let padded = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(padded) * u64::from(self.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);

        let (sender, receiver) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| RenderError::Read(error.to_string()))?;
        receiver
            .recv()
            .map_err(|error| RenderError::Read(error.to_string()))?
            .map_err(|error| RenderError::Read(error.to_string()))?;
        let mapped = readback
            .slice(..)
            .get_mapped_range()
            .map_err(|error| RenderError::Read(error.to_string()))?;
        let mut frame = Vec::with_capacity(row as usize * self.height as usize);
        for line in mapped.chunks(padded as usize) {
            frame.extend_from_slice(&line[..row as usize]);
        }
        drop(mapped);
        readback.unmap();
        Ok(frame)
    }

    /// Tells the compositor how big its window is now.
    pub fn resize(&mut self, width: u32, height: u32) {
        if let Some(window) = &mut self.window
            && width > 0
            && height > 0
        {
            window.config.width = width;
            window.config.height = height;
            window.surface.configure(&self.device, &window.config);
        }
    }

    /// Shows the stage's frame on the window, as large as fits with its
    /// shape kept and black around it. Returns whether a frame was shown:
    /// not while the window is hidden or changing.
    pub fn present(&mut self) -> bool {
        let Some(window) = &self.window else {
            return false;
        };
        let texture = match window.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture) => texture,
            wgpu::CurrentSurfaceTexture::Suboptimal(texture) => {
                drop(texture);
                window.surface.configure(&self.device, &window.config);
                return false;
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                window.surface.configure(&self.device, &window.config);
                return false;
            }
            _ => return false,
        };
        let view = texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("present"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("present"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let (x, y, w, h) = fitted(
                (self.width, self.height),
                (window.config.width, window.config.height),
            );
            pass.set_viewport(x, y, w, h, 0.0, 1.0);
            pass.set_pipeline(&window.pipeline);
            pass.set_bind_group(0, &window.group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([encoder.finish()]);
        self.queue.present(texture);
        true
    }

    fn prepare(&self, layer: &Layer<'_>) -> (wgpu::Buffer, wgpu::Buffer, wgpu::BindGroup) {
        let vertices: Vec<Vertex> = (0..4)
            .map(|corner| Vertex {
                position: layer.placement.corners[corner],
                uv: layer.placement.uv[corner],
            })
            .collect();
        let vertex_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("quad"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let index_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("quad indices"),
                contents: bytemuck::cast_slice(&[0_u16, 1, 2, 0, 2, 3]),
                usage: wgpu::BufferUsages::INDEX,
            });
        let frame = Frame {
            stage: [self.width as f32, self.height as f32],
            opacity: layer.opacity.clamp(0.0, 1.0),
            _pad: 0.0,
            color: [0, 1, 2].map(|row| {
                let [x, y, z] = layer.color.matrix[row];
                [x, y, z, layer.color.offset[row]]
            }),
            blur: blur_in_picture(layer),
        };
        let uniform = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("layer"),
                contents: bytemuck::bytes_of(&frame),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let texture = self.device.create_texture_with_data(
            &self.queue,
            &wgpu::TextureDescriptor {
                label: Some("picture"),
                size: wgpu::Extent3d {
                    width: layer.picture.width,
                    height: layer.picture.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &layer.picture.rgba,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("layer"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        (vertex_buffer, index_buffer, group)
    }
}

/// Where a stage of `stage` pixels goes in a window of `window` pixels: as
/// large as fits with its shape kept, in the middle. As `x, y, width, height`.
fn fitted(stage: (u32, u32), window: (u32, u32)) -> (f32, f32, f32, f32) {
    let scale = (window.0 as f32 / stage.0 as f32).min(window.1 as f32 / stage.1 as f32);
    let (width, height) = (stage.0 as f32 * scale, stage.1 as f32 * scale);
    (
        ((window.0 as f32 - width) / 2.0).floor(),
        ((window.1 as f32 - height) / 2.0).floor(),
        width.floor().max(1.0),
        height.floor().max(1.0),
    )
}

/// The blur of a layer as the picture's own share of its width and height:
/// a blur of so many stage pixels is a smaller share of a picture that is
/// drawn larger.
fn blur_in_picture(layer: &Layer<'_>) -> [f32; 4] {
    let Placement { corners, uv } = layer.placement;
    let span = |from: usize, to: usize| {
        let on_stage = (corners[to][0] - corners[from][0]).hypot(corners[to][1] - corners[from][1]);
        let in_picture = (uv[to][0] - uv[from][0]).hypot(uv[to][1] - uv[from][1]);
        if on_stage > 0.0 {
            layer.blur.max(0.0) * in_picture / on_stage
        } else {
            0.0
        }
    };
    [span(0, 1), span(0, 3), 0.0, 0.0]
}

/// The pipeline that puts a stage frame on a target of `format`, through
/// the projection in `uniform`, and what it reads from.
fn projector(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    stage: &wgpu::Texture,
    sampler: &wgpu::Sampler,
    uniform: &wgpu::Buffer,
) -> (wgpu::RenderPipeline, wgpu::BindGroup) {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("present"),
        source: wgpu::ShaderSource::Wgsl(include_str!("present.wgsl").into()),
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("present"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("present"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("present"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vertex_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fragment_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    let view = stage.create_view(&wgpu::TextureViewDescriptor::default());
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("present"),
        layout: &layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: uniform.as_entire_binding(),
            },
        ],
    });
    (pipeline, group)
}

impl Presenter {
    fn new(
        adapter: &wgpu::Adapter,
        device: &wgpu::Device,
        surface: wgpu::Surface<'static>,
        size: (u32, u32),
        stage: &wgpu::Texture,
        sampler: &wgpu::Sampler,
    ) -> Result<Self, RenderError> {
        let capabilities = surface.get_capabilities(adapter);
        // The frame's values go to the display as they are, so a format that
        // does not convert them is the one to take.
        let format = capabilities
            .formats
            .iter()
            .copied()
            .find(|format| !format.has_srgb_suffix())
            .or_else(|| capabilities.formats.first().copied())
            .ok_or_else(|| RenderError::Surface("the window has no usable format".into()))?;
        let mut config = surface
            .get_default_config(adapter, size.0.max(1), size.1.max(1))
            .ok_or_else(|| RenderError::Surface("the graphics adapter cannot draw on it".into()))?;
        config.format = format;
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(device, &config);

        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("projection"),
            contents: bytemuck::bytes_of(&Uniform::new(&Projection::default())),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let (pipeline, group) = projector(device, format, stage, sampler, &uniform);
        Ok(Self {
            surface,
            config,
            pipeline,
            group,
            uniform,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::place;
    use mazzalab_core::{Fit, Geometry};

    /// Opening graphics devices from several threads at once crashes some
    /// Windows drivers, so the tests that draw take turns.
    static GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// A compositor, or `None` on a machine with no graphics adapter at all
    /// (some CI runners), where the drawing tests have nothing to run on.
    fn compositor(
        width: u32,
        height: u32,
    ) -> Option<(Compositor, std::sync::MutexGuard<'static, ()>)> {
        let turn = GPU
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match Compositor::new(width, height) {
            Ok(compositor) => Some((compositor, turn)),
            Err(error) => {
                eprintln!("skipped: {error}");
                None
            }
        }
    }

    #[test]
    fn a_stage_is_fitted_into_a_window_with_its_shape() {
        assert_eq!(fitted((1920, 1080), (960, 540)), (0.0, 0.0, 960.0, 540.0));
        // A wider window leaves bars at the sides, a taller one above and below.
        assert_eq!(fitted((100, 50), (400, 100)), (100.0, 0.0, 200.0, 100.0));
        assert_eq!(fitted((100, 50), (100, 100)), (0.0, 25.0, 100.0, 50.0));
    }

    fn pixel(frame: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * width + x) * 4) as usize;
        [frame[at], frame[at + 1], frame[at + 2], frame[at + 3]]
    }

    fn close(a: [u8; 4], b: [u8; 4]) -> bool {
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2)
    }

    #[test]
    fn a_picture_lands_where_the_layout_says_and_blends_by_opacity() {
        let Some((mut compositor, _turn)) = compositor(64, 32) else {
            return;
        };
        let red = Picture::solid(4, 4, [255, 0, 0, 255]);
        let stage = (64.0, 32.0);
        let left_half = Geometry {
            fit: Fit::Stretch,
            x: -16.0,
            scale_x: 0.5,
            ..Geometry::default()
        };
        let layer = |opacity| Layer {
            picture: &red,
            placement: place(&left_half, stage, None),
            opacity,
            color: ColorTransform::NONE,
            blur: 0.0,
        };
        // Opaque red on the left half over black.
        let frame = compositor
            .render(&[layer(1.0)], [0.0, 0.0, 0.0, 1.0])
            .unwrap();
        assert_eq!(frame.len(), 64 * 32 * 4);
        assert!(close(pixel(&frame, 64, 8, 16), [255, 0, 0, 255]));
        assert!(close(pixel(&frame, 64, 56, 16), [0, 0, 0, 255]));

        // Half opaque: halfway to black.
        let frame = compositor
            .render(&[layer(0.5)], [0.0, 0.0, 0.0, 1.0])
            .unwrap();
        assert!(close(pixel(&frame, 64, 8, 16), [128, 0, 0, 255]));
    }

    #[test]
    fn later_layers_go_over_earlier_ones_and_pictures_keep_their_orientation() {
        let Some((mut compositor, _turn)) = compositor(32, 32) else {
            return;
        };
        // Top row white, bottom row blue.
        let mut rgba = Vec::new();
        for color in [[255, 255, 255, 255], [0, 0, 255, 255]] {
            rgba.extend(color.repeat(2));
        }
        let split = Picture::new(2, 2, rgba).unwrap();
        let green = Picture::solid(1, 1, [0, 255, 0, 255]);
        let stage = (32.0, 32.0);
        let whole = place(&Geometry::default(), stage, Some((2.0, 2.0)));
        let corner = place(
            &Geometry {
                fit: Fit::Stretch,
                scale_x: 0.25,
                scale_y: 0.25,
                x: -12.0,
                y: -12.0,
                ..Geometry::default()
            },
            stage,
            None,
        );
        let frame = compositor
            .render(
                &[
                    Layer {
                        picture: &split,
                        placement: whole,
                        opacity: 1.0,
                        color: ColorTransform::NONE,
                        blur: 0.0,
                    },
                    Layer {
                        picture: &green,
                        placement: corner,
                        opacity: 1.0,
                        color: ColorTransform::NONE,
                        blur: 0.0,
                    },
                ],
                [0.0, 0.0, 0.0, 1.0],
            )
            .unwrap();
        assert!(close(pixel(&frame, 32, 28, 4), [255, 255, 255, 255]));
        assert!(close(pixel(&frame, 32, 28, 28), [0, 0, 255, 255]));
        assert!(close(pixel(&frame, 32, 2, 2), [0, 255, 0, 255]));
    }

    #[test]
    fn colour_effects_change_the_colours_the_picture_is_drawn_in() {
        use mazzalab_core::{PictureEffect, PictureEffectKind, color_transform};
        let Some((mut compositor, _turn)) = compositor(16, 16) else {
            return;
        };
        let orange = Picture::solid(2, 2, [255, 128, 0, 255]);
        let whole = place(&Geometry::default(), (16.0, 16.0), Some((2.0, 2.0)));
        let drawn = |compositor: &mut Compositor, effects: &[PictureEffect]| {
            let frame = compositor
                .render(
                    &[Layer {
                        picture: &orange,
                        placement: whole,
                        opacity: 1.0,
                        color: color_transform(effects),
                        blur: 0.0,
                    }],
                    [0.0, 0.0, 0.0, 1.0],
                )
                .unwrap();
            pixel(&frame, 16, 8, 8)
        };
        let effect = |kind, amount| PictureEffect { kind, amount };
        assert!(close(drawn(&mut compositor, &[]), [255, 128, 0, 255]));
        // The negative.
        assert!(close(
            drawn(&mut compositor, &[effect(PictureEffectKind::Invert, 100.0)]),
            [0, 127, 255, 255]
        ));
        // Half as bright.
        assert!(close(
            drawn(
                &mut compositor,
                &[effect(PictureEffectKind::Brightness, 50.0)]
            ),
            [128, 64, 0, 255]
        ));
        // Grey: the same in every channel.
        let grey = drawn(
            &mut compositor,
            &[effect(PictureEffectKind::Grayscale, 100.0)],
        );
        assert!(grey[0].abs_diff(grey[1]) <= 2 && grey[1].abs_diff(grey[2]) <= 2);
    }

    #[test]
    fn a_blur_softens_an_edge_and_leaves_flat_colour_alone() {
        let Some((mut compositor, _turn)) = compositor(64, 64) else {
            return;
        };
        // White on the left half, black on the right.
        let mut rgba = Vec::new();
        for _ in 0..64 {
            for x in 0..64 {
                rgba.extend(if x < 32 { [255; 4] } else { [0, 0, 0, 255] });
            }
        }
        let halves = Picture::new(64, 64, rgba).unwrap();
        let whole = place(&Geometry::default(), (64.0, 64.0), Some((64.0, 64.0)));
        let drawn = |compositor: &mut Compositor, blur: f32| {
            compositor
                .render(
                    &[Layer {
                        picture: &halves,
                        placement: whole,
                        opacity: 1.0,
                        color: ColorTransform::NONE,
                        blur,
                    }],
                    [0.0, 0.0, 0.0, 1.0],
                )
                .unwrap()
        };
        let sharp = drawn(&mut compositor, 0.0);
        assert_eq!(pixel(&sharp, 64, 28, 32)[0], 255);
        assert_eq!(pixel(&sharp, 64, 36, 32)[0], 0);
        let soft = drawn(&mut compositor, 8.0);
        let before = pixel(&soft, 64, 28, 32)[0];
        let after = pixel(&soft, 64, 36, 32)[0];
        assert!((130..230).contains(&before), "before the edge: {before}");
        assert!((25..125).contains(&after), "after the edge: {after}");
        // Inside the white, the taps reach the picture's own edge, where what
        // is beyond is clear, and only a little is lost.
        assert!(pixel(&soft, 64, 12, 32)[0] > 240);
    }

    /// A stage frame of one flat colour, projected.
    fn projected(compositor: &mut Compositor, projection: Projection) -> Vec<u8> {
        let white = Picture::solid(2, 2, [255; 4]);
        let whole = place(
            &Geometry {
                fit: Fit::Stretch,
                ..Geometry::default()
            },
            (compositor.size().0 as f64, compositor.size().1 as f64),
            Some((2.0, 2.0)),
        );
        compositor.draw(
            &[Layer {
                picture: &white,
                placement: whole,
                opacity: 1.0,
                color: ColorTransform::NONE,
                blur: 0.0,
            }],
            [0.0, 0.0, 0.0, 1.0],
        );
        compositor.set_projection(projection);
        compositor.project().unwrap()
    }

    #[test]
    fn a_stage_without_a_projection_comes_out_as_it_went_in() {
        let Some((mut compositor, _turn)) = compositor(32, 32) else {
            return;
        };
        let frame = projected(&mut compositor, Projection::default());
        assert!(close(pixel(&frame, 32, 1, 1), [255, 255, 255, 255]));
        assert!(close(pixel(&frame, 32, 16, 16), [255, 255, 255, 255]));
        assert!(close(pixel(&frame, 32, 30, 30), [255, 255, 255, 255]));
    }

    #[test]
    fn a_corner_pin_leaves_black_where_the_stage_does_not_reach() {
        use mazzalab_core::Projection;
        let Some((mut compositor, _turn)) = compositor(64, 64) else {
            return;
        };
        // The stage pulled in to the middle half of the output.
        let frame = projected(
            &mut compositor,
            Projection {
                corners: [[250, 250], [750, 250], [750, 750], [250, 750]],
                ..Projection::default()
            },
        );
        assert!(close(pixel(&frame, 64, 32, 32), [255, 255, 255, 255]));
        assert!(close(pixel(&frame, 64, 4, 4), [0, 0, 0, 255]));
        assert!(close(pixel(&frame, 64, 60, 32), [0, 0, 0, 255]));

        // A trapezoid, narrower at the top: the top corners are black, the
        // bottom ones are still the picture.
        let frame = projected(
            &mut compositor,
            Projection {
                corners: [[250, 0], [750, 0], [1000, 1000], [0, 1000]],
                ..Projection::default()
            },
        );
        assert!(close(pixel(&frame, 64, 4, 2), [0, 0, 0, 255]));
        assert!(close(pixel(&frame, 64, 32, 2), [255, 255, 255, 255]));
        assert!(close(pixel(&frame, 64, 4, 61), [255, 255, 255, 255]));
    }

    #[test]
    fn an_edge_blend_fades_the_picture_as_the_formula_says() {
        use crate::projection::blend_weight;
        use mazzalab_core::{EdgeBlend, Projection};
        let Some((mut compositor, _turn)) = compositor(100, 20) else {
            return;
        };
        let blend = EdgeBlend {
            left: 300,
            right: 0,
            top: 0,
            bottom: 0,
            gamma: 220,
        };
        let frame = projected(
            &mut compositor,
            Projection {
                blend,
                ..Projection::default()
            },
        );
        for x in [3_u32, 10, 20, 29, 40, 80] {
            let expected = blend_weight([(x as f32 + 0.5) / 100.0, 0.5], &blend);
            let got = f32::from(pixel(&frame, 100, x, 10)[0]) / 255.0;
            assert!(
                (got - expected).abs() < 0.03,
                "x {x}: {got}, wanted {expected}"
            );
        }
        // Dark at the edge, whole from the blend's width on.
        assert!(pixel(&frame, 100, 0, 10)[0] < 40);
        assert_eq!(pixel(&frame, 100, 50, 10)[0], 255);
    }

    #[test]
    fn the_alignment_grid_draws_lines_and_nothing_of_the_picture() {
        use mazzalab_core::Projection;
        let Some((mut compositor, _turn)) = compositor(100, 100) else {
            return;
        };
        let frame = projected(
            &mut compositor,
            Projection {
                grid: true,
                ..Projection::default()
            },
        );
        // On a line (every tenth) and between lines.
        assert!(close(pixel(&frame, 100, 50, 25), [255, 255, 255, 255]));
        assert!(close(pixel(&frame, 100, 55, 55), [0, 0, 0, 255]));
        assert!(close(pixel(&frame, 100, 0, 55), [255, 255, 255, 255]));
    }

    #[test]
    fn a_mesh_moves_the_picture_and_a_mask_blacks_part_of_it_out() {
        use mazzalab_core::{MESH_SIZE, Projection};
        let Some((mut compositor, _turn)) = compositor(100, 100) else {
            return;
        };
        // Every control point pushed a fifth to the right: the picture slides
        // over, and the strip it leaves behind is black.
        let frame = projected(
            &mut compositor,
            Projection {
                mesh: vec![[200, 0]; MESH_SIZE * MESH_SIZE],
                ..Projection::default()
            },
        );
        assert!(close(pixel(&frame, 100, 10, 50), [0, 0, 0, 255]));
        assert!(close(pixel(&frame, 100, 30, 50), [255, 255, 255, 255]));
        assert!(close(pixel(&frame, 100, 90, 50), [255, 255, 255, 255]));

        // A mask over the top left half: black there, picture elsewhere.
        let frame = projected(
            &mut compositor,
            Projection {
                masks: vec![vec![[0, 0], [1000, 0], [0, 1000]]],
                ..Projection::default()
            },
        );
        assert!(close(pixel(&frame, 100, 20, 20), [0, 0, 0, 255]));
        assert!(close(pixel(&frame, 100, 80, 80), [255, 255, 255, 255]));
    }

    #[test]
    fn a_picture_of_the_wrong_size_is_refused() {
        assert!(Picture::new(2, 2, vec![0; 15]).is_err());
        assert!(Picture::new(0, 2, Vec::new()).is_err());
    }
}
