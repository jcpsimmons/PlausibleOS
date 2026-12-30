//! Shared-memory Metal presentation. A slot is never written while the GPU is reading it.
use core_graphics_types::geometry::CGSize;
use metal::{
    CommandBuffer, CommandQueue, CompileOptions, Device, MTLClearColor, MTLCommandBufferStatus,
    MTLLoadAction, MTLPixelFormat, MTLPrimitiveType, MTLRegion, MTLStorageMode, MTLStoreAction,
    MTLTextureUsage, MTLViewport, MetalDrawableRef, MetalLayer, RenderPassDescriptor,
    RenderPipelineDescriptor, RenderPipelineState, Texture, TextureDescriptor, TextureRef,
};
use objc::rc::autoreleasepool;
use winit::{dpi::PhysicalSize, window::Window};

use crate::{
    api::Cursor,
    gdi::Canvas,
    layout::{Area, Layout, Mode},
    pointer::{self, Patch},
};

const FORMAT: MTLPixelFormat = MTLPixelFormat::BGRA8Unorm;

#[derive(Default)]
struct Slot {
    input: Option<Texture>,
    pending: Option<CommandBuffer>,
}

impl Slot {
    fn wait(&mut self) -> Result<(), String> {
        if let Some(buffer) = self.pending.take() {
            buffer.wait_until_completed();
            if buffer.status() != MTLCommandBufferStatus::Completed {
                return Err(format!("Metal command failed ({:?})", buffer.status()));
            }
        }
        Ok(())
    }
}

struct Renderer {
    device: Device,
    queue: CommandQueue,
    pipeline: RenderPipelineState,
    slots: [Slot; 3],
    next_slot: usize,
}

impl Renderer {
    fn new() -> Result<Self, String> {
        let device = Device::system_default().ok_or("No Metal device available")?;
        let queue = device.new_command_queue();
        let shaders = device
            .new_library_with_source(include_str!("present.metal"), &CompileOptions::new())?;
        let descriptor = RenderPipelineDescriptor::new();
        let vertex = shaders.get_function("desktop_vertex", None)?;
        let fragment = shaders.get_function("desktop_pixel", None)?;
        descriptor.set_vertex_function(Some(&vertex));
        descriptor.set_fragment_function(Some(&fragment));
        descriptor
            .color_attachments()
            .object_at(0)
            .unwrap()
            .set_pixel_format(FORMAT);
        let pipeline = device.new_render_pipeline_state(&descriptor)?;
        Ok(Self {
            device,
            queue,
            pipeline,
            slots: Default::default(),
            next_slot: 0,
        })
    }

    fn draw(
        &mut self,
        pixels: &[u32],
        size: (u64, u64),
        target: &TextureRef,
        area: Area,
        drawable: Option<&MetalDrawableRef>,
        pointer: Option<&Patch>,
    ) -> Result<(), String> {
        let (w, h) = size;
        if w == 0 || h == 0 || w.checked_mul(h) != Some(pixels.len() as u64) {
            return Err(format!("Inconsistent desktop dimensions {w}x{h}"));
        }
        let index = self.next_slot;
        self.next_slot = (index + 1) % self.slots.len();
        let slot = &mut self.slots[index];
        slot.wait()?;
        if slot
            .input
            .as_ref()
            .is_none_or(|t| t.width() != w || t.height() != h)
        {
            slot.input = Some(texture(&self.device, w, h, MTLTextureUsage::ShaderRead));
        }
        let input = slot.input.as_ref().unwrap();
        input.replace_region(
            MTLRegion::new_2d(0, 0, w, h),
            0,
            pixels.as_ptr().cast(),
            w * 4,
        );

        if let Some(patch) = pointer {
            let r = patch.rect;
            input.replace_region(
                MTLRegion::new_2d(r.x as u64, r.y as u64, r.w as u64, r.h as u64),
                0,
                patch.pixels.as_ptr().cast(),
                r.w as u64 * 4,
            );
        }

        let descriptor = RenderPassDescriptor::new();
        let color = descriptor.color_attachments().object_at(0).unwrap();
        color.set_texture(Some(target));
        color.set_load_action(MTLLoadAction::Clear);
        color.set_clear_color(MTLClearColor::new(0.0, 0.0, 0.0, 1.0));
        color.set_store_action(MTLStoreAction::Store);
        let buffer = self.queue.new_command_buffer();
        let encoder = buffer.new_render_command_encoder(descriptor);
        encoder.set_render_pipeline_state(&self.pipeline);
        encoder.set_viewport(MTLViewport {
            originX: area.x as f64,
            originY: area.y as f64,
            width: area.w as f64,
            height: area.h as f64,
            znear: 0.0,
            zfar: 1.0,
        });
        encoder.set_fragment_texture(0, Some(input));
        encoder.draw_primitives(MTLPrimitiveType::Triangle, 0, 3);
        encoder.end_encoding();
        if let Some(drawable) = drawable {
            buffer.present_drawable(drawable);
        }
        buffer.commit();
        slot.pending = Some(buffer.to_owned());
        Ok(())
    }
}

fn texture(device: &Device, w: u64, h: u64, usage: MTLTextureUsage) -> Texture {
    let desc = TextureDescriptor::new();
    desc.set_width(w);
    desc.set_height(h);
    desc.set_pixel_format(FORMAT);
    desc.set_storage_mode(MTLStorageMode::Shared);
    desc.set_usage(usage);
    device.new_texture(&desc)
}

pub(super) struct Display {
    renderer: Renderer,
    layer: MetalLayer,
}

impl Display {
    pub(super) fn new(window: &Window) -> Result<Self, String> {
        let renderer = Renderer::new()?;
        let mut layer = MetalLayer::new();
        layer.set_device(&renderer.device);
        layer.set_pixel_format(FORMAT);
        layer.set_opaque(true);
        layer.set_framebuffer_only(true);
        layer.set_presents_with_transaction(false);
        super::appkit::attach_layer(window, &mut layer)?;
        let display = Self { renderer, layer };
        display.resize(window.inner_size(), window.scale_factor());
        Ok(display)
    }

    pub(super) fn wait(&mut self) -> Result<(), String> {
        for slot in &mut self.renderer.slots {
            slot.wait()?;
        }
        Ok(())
    }

    pub(super) fn resize(&self, size: PhysicalSize<u32>, dpi: f64) {
        self.layer.set_contents_scale(dpi);
        self.layer.set_drawable_size(CGSize::new(
            size.width.max(1) as f64,
            size.height.max(1) as f64,
        ));
    }

    pub(super) fn present(
        &mut self,
        canvas: &Canvas,
        layout: Layout,
        cursor: Option<(i32, i32, Cursor)>,
    ) -> Result<bool, String> {
        autoreleasepool(|| {
            let Some(drawable) = self.layer.next_drawable() else {
                return Ok(false);
            };
            let target = drawable.texture();
            let (w, h) = (canvas.w as u64, canvas.h as u64);
            let patch = cursor.and_then(|(x, y, kind)| pointer::overlay(canvas, x, y, kind));
            self.renderer.draw(
                &canvas.pixels,
                (w, h),
                target,
                layout.area,
                Some(drawable),
                patch.as_ref(),
            )?;
            Ok(true)
        })
    }
}

/// Draw to a real Metal render target without creating an NSApplication or window.
/// The non-square test pattern catches axis flips and channel transpositions.
pub fn metal_test() -> Result<(), String> {
    autoreleasepool(|| {
        let mut renderer = Renderer::new()?;
        let (w, h) = (17, 11);
        let source: Vec<u32> = (0..w * h)
            .map(|i| ((i * 67 % 256) << 16 | (i * 11 % 256) << 8 | (i * 3 % 256)) as u32)
            .collect();
        for scale in [1, 2, 3, 4] {
            let (ow, oh) = (w * scale, h * scale);
            let output = texture(&renderer.device, ow, oh, MTLTextureUsage::RenderTarget);
            renderer.draw(
                &source,
                (w, h),
                &output,
                Area {
                    x: 0,
                    y: 0,
                    w: ow as u32,
                    h: oh as u32,
                },
                None,
                None,
            )?;
            for slot in &mut renderer.slots {
                slot.wait()?;
            }
            let mut data = vec![0_u32; (ow * oh) as usize];
            output.get_bytes(
                data.as_mut_ptr().cast(),
                ow * 4,
                MTLRegion::new_2d(0, 0, ow, oh),
                0,
            );
            for (offset, &word) in data.iter().enumerate() {
                let (x, y) = (offset as u64 % ow, offset as u64 / ow);
                let expected = 0xff00_0000 | source[(y / scale * w + x / scale) as usize];
                if word != expected {
                    return Err(format!(
                        "Metal {scale}x at ({x},{y}): expected {expected:#010x}, read {word:#010x}"
                    ));
                }
            }
        }
        // Deliberately odd margins and a non-integer aspect ratio prove
        // that the 640x480 image is centered, never stretched or filtered.
        let size = PhysicalSize::new(1711, 1019);
        let layout = Layout::new(size, Mode::Vga, 2.0, None);
        let mut source = Canvas::new(640, 480);
        for (i, px) in source.pixels.iter_mut().enumerate() {
            *px = 0x0080_0000 | i as u32;
        }
        let patch = pointer::overlay(&source, 320, 240, Cursor::Arrow);
        let output = texture(&renderer.device, 1711, 1019, MTLTextureUsage::RenderTarget);
        renderer.draw(
            &source.pixels,
            (640, 480),
            &output,
            layout.area,
            None,
            patch.as_ref(),
        )?;
        pointer::draw_cursor(&mut source, 320, 240, Cursor::Arrow);
        for slot in &mut renderer.slots {
            slot.wait()?;
        }
        let mut data = vec![0u32; 1711 * 1019];
        output.get_bytes(
            data.as_mut_ptr().cast(),
            1711 * 4,
            MTLRegion::new_2d(0, 0, 1711, 1019),
            0,
        );
        for (i, &pixel) in data.iter().enumerate() {
            let (x, y) = (i % 1711, i / 1711);
            let expected = if (215..1495).contains(&x) && (29..989).contains(&y) {
                source.pixels[(y - 29) / 2 * 640 + (x - 215) / 2]
            } else {
                0
            };
            if pixel != expected | 0xff00_0000 {
                return Err(format!("VGA presentation mismatch at ({x},{y})"));
            }
        }
        println!(
            "Metal OK on {}: opaque BGRA, nearest 1x-4x, pixel-exact 640x480 VGA with pointer and 2x letterboxing",
            renderer.device.name()
        );
        Ok(())
    })
}
