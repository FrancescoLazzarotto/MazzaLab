//! Draws layers onto a stage-sized texture.

use bytemuck::{Pod, Zeroable};
use thiserror::Error;
use wgpu::util::DeviceExt;

use crate::layout::Placement;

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
}

impl Compositor {
    /// A compositor for a stage of `width`×`height` pixels. It takes the
    /// best adapter there is, a software one if nothing else.
    pub fn new(width: u32, height: u32) -> Result<Self, RenderError> {
        pollster::block_on(Self::open(width.max(1), height.max(1)))
    }

    async fn open(width: u32, height: u32) -> Result<Self, RenderError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: None,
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
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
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
        })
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
            self.target.as_image_copy(),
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
                    },
                    Layer {
                        picture: &green,
                        placement: corner,
                        opacity: 1.0,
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
    fn a_picture_of_the_wrong_size_is_refused() {
        assert!(Picture::new(2, 2, vec![0; 15]).is_err());
        assert!(Picture::new(0, 2, Vec::new()).is_err());
    }
}
