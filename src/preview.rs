//! What the snap preview looks like, and the one draw that makes it.
//!
//! Apart from the layer surfaces it is shown on, so that a test can draw a
//! frame into a texture.

// Eternal Darkness tokens (Theme.qml is the source of truth).
// #e0263c
const BORDER_RGB: [f32; 3] = [0.878, 0.149, 0.235];
// #8f1e2d
const FILL_RGB: [f32; 3] = [0.561, 0.118, 0.176];
const FILL_ALPHA_FLOATING: f32 = 0.16;
const FILL_ALPHA_TILING: f32 = 0.26;
const BORDER_ALPHA: f32 = 0.9;
const BORDER_WIDTH: f32 = 2.0;
const CORNER_RADIUS: f32 = 10.0;

/// Size of `Uniforms` in shader.wgsl.
const UNIFORMS_SIZE: usize = 64;

/// One frame of the preview, in logical coordinates.
pub struct Preview {
    /// x, y, width, height.
    pub rect: [f32; 4],
    pub alpha: f32,
    pub tiling: bool,
    /// The output's scale: physical pixels per logical one.
    pub scale: f32,
}

impl Preview {
    /// The bytes of `Uniforms` in shader.wgsl.
    fn uniforms(&self) -> [u8; UNIFORMS_SIZE] {
        let [x, y, w, h] = self.rect;
        let scale = self.scale;
        let fill_alpha = if self.tiling {
            FILL_ALPHA_TILING
        } else {
            FILL_ALPHA_FLOATING
        };
        let data: [f32; UNIFORMS_SIZE / 4] = [
            x * scale,
            y * scale,
            w * scale,
            h * scale,
            BORDER_RGB[0],
            BORDER_RGB[1],
            BORDER_RGB[2],
            BORDER_ALPHA,
            FILL_RGB[0],
            FILL_RGB[1],
            FILL_RGB[2],
            fill_alpha,
            CORNER_RADIUS * scale,
            self.alpha,
            BORDER_WIDTH * scale,
            0.0,
        ];
        let mut bytes = [0u8; UNIFORMS_SIZE];
        for (i, v) in data.iter().enumerate() {
            bytes[i * 4..i * 4 + 4].copy_from_slice(&v.to_ne_bytes());
        }
        bytes
    }
}

/// Draws previews into textures of one format.
pub struct Painter {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniforms: wgpu::Buffer,
}

impl Painter {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("snap-preview"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("snap-preview-uniforms"),
            size: UNIFORMS_SIZE as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bind_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("snap-preview"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // Single draw over a transparent clear; premultiplied
                    // output is written as-is.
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
        Painter {
            pipeline,
            bind_group,
            uniforms,
        }
    }

    /// The commands that clear `view` and draw `preview` into it, for the
    /// caller to submit.
    pub fn draw(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &wgpu::TextureView,
        preview: &Preview,
    ) -> wgpu::CommandBuffer {
        queue.write_buffer(&self.uniforms, 0, &preview.uniforms());
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if preview.alpha > 0.003 {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        encoder.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    const SIZE: u32 = 64;

    /// One device for every test, kept to the end: the Vulkan loader crashes
    /// when one instance is made while another goes, as tests side by side do.
    fn gpu() -> &'static (wgpu::Device, wgpu::Queue) {
        static GPU: OnceLock<(wgpu::Device, wgpu::Queue)> = OnceLock::new();
        GPU.get_or_init(|| {
            let instance = wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle_from_env(),
            );
            let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
                .expect("a wgpu adapter");
            pollster::block_on(adapter.request_device(&Default::default())).expect("a wgpu device")
        })
    }

    /// Draws `previews` one after another into one texture, away from any
    /// window, and gives its pixels back as RGBA.
    fn draw(previews: &[Preview]) -> Vec<[u8; 4]> {
        let (device, queue) = gpu();
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let size = wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let painter = Painter::new(device, format);
        for preview in previews {
            queue.submit([painter.draw(device, queue, &view, preview)]);
        }

        // 64 pixels of 4 bytes are the 256 a row of a copy has to be a multiple of.
        let row = SIZE * 4;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (row * SIZE) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            size,
        );
        queue.submit([encoder.finish()]);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, |done| done.expect("mapped"));
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("the copy done");
        let bytes = buffer.slice(..).get_mapped_range().expect("mapped");
        bytes.as_chunks::<4>().0.to_vec()
    }

    fn at(pixels: &[[u8; 4]], x: u32, y: u32) -> [u8; 4] {
        pixels[(y * SIZE + x) as usize]
    }

    /// `rgb` at `alpha` as the compositor takes it: premultiplied.
    fn assert_premultiplied(pixel: [u8; 4], rgb: [f32; 3], alpha: f32) {
        let wanted = [rgb[0] * alpha, rgb[1] * alpha, rgb[2] * alpha, alpha];
        for (got, wanted) in pixel.iter().zip(wanted) {
            assert!(
                (*got as f32 - wanted * 255.0).abs() <= 1.0,
                "{pixel:?}, wanted {rgb:?} at {alpha}"
            );
        }
    }

    // The half pixels put a pixel's centre in the middle of the 2 px border,
    // where neither edge softens it.
    fn preview() -> Preview {
        Preview {
            rect: [8.5, 8.5, 40.0, 40.0],
            alpha: 1.0,
            tiling: false,
            scale: 1.0,
        }
    }

    #[test]
    fn a_preview_is_a_bordered_translucent_rounded_rect() {
        let pixels = draw(&[preview()]);
        assert_premultiplied(at(&pixels, 28, 28), FILL_RGB, FILL_ALPHA_FLOATING);
        assert_premultiplied(at(&pixels, 9, 28), BORDER_RGB, BORDER_ALPHA);
        assert_premultiplied(at(&pixels, 28, 9), BORDER_RGB, BORDER_ALPHA);
        // Outside, and in the corner that the radius cuts off.
        assert_eq!(at(&pixels, 4, 28), [0; 4]);
        assert_eq!(at(&pixels, 9, 9), [0; 4]);
    }

    #[test]
    fn tiling_fills_deeper_and_a_fade_dims_everything() {
        let pixels = draw(&[Preview {
            alpha: 0.5,
            tiling: true,
            ..preview()
        }]);
        assert_premultiplied(at(&pixels, 28, 28), FILL_RGB, FILL_ALPHA_TILING * 0.5);
        assert_premultiplied(at(&pixels, 9, 28), BORDER_RGB, BORDER_ALPHA * 0.5);
    }

    #[test]
    fn the_scale_applies_to_the_border_too() {
        let pixels = draw(&[Preview {
            rect: [4.0, 4.0, 24.0, 24.0],
            scale: 2.0,
            ..preview()
        }]);
        // The border's 2 px are 8 to 12 here, softened by one pixel each way.
        assert_premultiplied(at(&pixels, 9, 32), BORDER_RGB, BORDER_ALPHA);
        assert_premultiplied(at(&pixels, 10, 32), BORDER_RGB, BORDER_ALPHA);
        assert_premultiplied(at(&pixels, 32, 32), FILL_RGB, FILL_ALPHA_FLOATING);
    }

    #[test]
    fn a_faded_out_preview_leaves_nothing_behind() {
        let gone = Preview {
            alpha: 0.0,
            ..preview()
        };
        let pixels = draw(&[preview(), gone]);
        assert!(pixels.iter().all(|pixel| *pixel == [0; 4]));
    }
}
