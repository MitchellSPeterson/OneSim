//! Liquid Glass and scroll-edge backdrops on the GPU.
//!
//! Operates on the frame accumulated so far (`acc`, an `Rgba8Unorm` texture, straight alpha). Per backdrop node
//! one command buffer runs compute passes that mirror `onesim_render::glass` (same parameters from
//! `spec_params`, same sRGB-encoded arithmetic):
//!
//! 1. `snapshot`: copy the padded region around the shape (mirror-folded for flat materials) into scratch `A`;
//!    for the scroll edge, `edge_down` averages the band into `A` instead.
//! 2. `blur_h`/`blur_v` x3: Kovesi box blur with the CPU's radii (`glass::box_radii`), edges replicated.
//! 3. Shadows (glass halo, node shadow): coverage of the rounded rect on a coarse grid (about sigma/4 pixels per
//!    cell), exact gaussian on the grid (`gauss_h`/`gauss_v`), bilinear lookup when compositing.
//! 4. `glass_composite.wgsl`: per pixel, in the CPU's order: ancestor clip coverage, halo, glass (lens, colour
//!    transform, tint, rim), node shadow, scroll edge. Reads `acc`, writes the frame target.
//!
//! Finally the touched region is copied from the target back into `acc`.

use onesim_display::display::{DisplayList, GlassMember, RRect};
use onesim_display::glass::{self as g, GlassSpec, GlassVariant, ScrollEdge};
use onesim_display::Color;
use std::num::NonZeroU64;
use vello::wgpu;

const PASSES: &str = include_str!("shaders/glass_passes.wgsl");
const COMPOSITE: &str = include_str!("shaders/glass_composite.wgsl");
/// Dynamic-offset uniform slots per node (snapshot 1 + blur 6, halo 3, own shadow 3 = 13).
const SLOTS: u64 = 16;
/// `P` in `glass_passes.wgsl`: four vec4<i32> + four vec4<f32>.
const P_SIZE: u64 = 128;
/// `C` in `glass_composite.wgsl`: 7 vec4<i32> + 11 vec4<f32> = 18 vec4.
const C_SIZE: u64 = 18 * 16;
const SCRATCH: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

type Ints = [[i32; 4]; 4];
type Floats = [[f32; 4]; 4];

struct Pipes {
    snapshot: wgpu::ComputePipeline,
    edge_down: wgpu::ComputePipeline,
    blur_h: wgpu::ComputePipeline,
    blur_v: wgpu::ComputePipeline,
    shadow_cov: wgpu::ComputePipeline,
    gauss_h: wgpu::ComputePipeline,
    gauss_v: wgpu::ComputePipeline,
    composite: wgpu::ComputePipeline,
}

struct Img {
    w: u32,
    h: u32,
    _tex: wgpu::Texture,
    view: wgpu::TextureView,
}

/// Scratch textures, composite data and the bind groups over them (rebuilt when any of them or the frame textures change).
struct Scratch {
    gen: u64,
    a: Img,
    b: Img,
    h0: Img,
    h1: Img,
    o0: Img,
    o1: Img,
    params: wgpu::Buffer,
    params_cap: u64,
    acc_a: wgpu::BindGroup,
    a_b: wgpu::BindGroup,
    b_a: wgpu::BindGroup,
    a_h0: wgpu::BindGroup,
    h0_h1: wgpu::BindGroup,
    h1_h0: wgpu::BindGroup,
    a_o0: wgpu::BindGroup,
    o0_o1: wgpu::BindGroup,
    o1_o0: wgpu::BindGroup,
    comp: wgpu::BindGroup,
}

/// The frame textures a node is composited on.
pub(crate) struct Surfaces<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub acc: &'a wgpu::Texture,
    pub acc_view: &'a wgpu::TextureView,
    pub target: &'a wgpu::Texture,
    pub target_view: &'a wgpu::TextureView,
    /// Changes whenever `acc` / `target` are re-created.
    pub gen: u64,
    pub size: (u32, u32),
}

/// An own shadow in device pixels (`color` carries node opacity).
pub(crate) struct OwnShadow {
    pub shape: RRect,
    pub color: Color,
    pub sigma: f32,
    pub dx: f32,
    pub dy: f32,
}

/// What one composite pass draws: any of glass (with its halo and optional metaball members), a shadow and the scroll edge.
pub(crate) struct Backdrop<'a> {
    pub glass: Option<(&'a GlassSpec, RRect, f32, &'a [GlassMember], f32)>,
    pub opacity: f32,
    pub shadow: Option<OwnShadow>,
    pub edge: Option<ScrollEdge>,
}

pub(crate) struct GlassGpu {
    pipes: Pipes,
    bgl_pass: wgpu::BindGroupLayout,
    bgl_comp: wgpu::BindGroupLayout,
    linear_sampler: wgpu::Sampler,
    stride: u64,
    uniform: wgpu::Buffer,
    comp: wgpu::Buffer,
    slots: Vec<u8>,
    params_cpu: Vec<u8>,
    jobs: Vec<(Job, u32, (u32, u32))>,
    scratch: Option<Scratch>,
}

struct ShadowPlan {
    /// Grid origin (page px), size (cells) and cell size (px).
    gx0: i32,
    gy0: i32,
    gw: u32,
    gh: u32,
    f: i32,
    sigma_cells: f32,
    shape: [f32; 4],
    r: f32,
    ellipse: bool,
    rgb: [f32; 3],
    alpha: f32,
}

impl ShadowPlan {
    /// A shadow of the device-pixel shape `b = (x, y, w, h)` with corner radius `r`, offset `(dx, dy)`.
    fn new(b: (f32, f32, f32, f32), r: f32, ellipse: bool, sigma: f32, dx: f32, dy: f32, rgba: [u8; 4]) -> Self {
        let sigma = sigma.max(0.5);
        let pad = (sigma * 3.0).ceil() + 2.0;
        let (px, py) = (b.0 + dx, b.1 + dy);
        let (w, h) = ((b.2 + 2.0 * pad).ceil() as u32 + 1, (b.3 + 2.0 * pad).ceil() as u32 + 1);
        let f = ((sigma / 4.0).floor() as i32).max(1);
        ShadowPlan {
            gx0: (px.floor() - pad) as i32,
            gy0: (py.floor() - pad) as i32,
            gw: w.div_ceil(f as u32),
            gh: h.div_ceil(f as u32),
            f,
            sigma_cells: sigma / f as f32,
            shape: [px, py, b.2, b.3],
            r,
            ellipse,
            rgb: [rgba[0] as f32, rgba[1] as f32, rgba[2] as f32],
            alpha: rgba[3] as f32 / 255.0,
        }
    }

    /// Page rectangle `(x0, y0, x1, y1)` the shadow covers.
    fn rect(&self) -> (i32, i32, i32, i32) {
        (self.gx0, self.gy0, self.gx0 + (self.gw as i32) * self.f, self.gy0 + (self.gh as i32) * self.f)
    }
}

fn u8c(v: f32) -> u8 {
    (v * 255.0).round() as u8
}

fn put_i(out: &mut Vec<u8>, v: &[[i32; 4]]) {
    v.iter().flatten().for_each(|x| out.extend_from_slice(&x.to_le_bytes()));
}

fn put_f(out: &mut Vec<u8>, v: &[[f32; 4]]) {
    v.iter().flatten().for_each(|x| out.extend_from_slice(&x.to_le_bytes()));
}

fn put_i_slice(out: &mut [u8], pos: &mut usize, v: &[[i32; 4]]) {
    for x in v.iter().flatten() {
        out[*pos..*pos + 4].copy_from_slice(&x.to_le_bytes());
        *pos += 4;
    }
}

fn put_f_slice(out: &mut [u8], pos: &mut usize, v: &[[f32; 4]]) {
    for x in v.iter().flatten() {
        out[*pos..*pos + 4].copy_from_slice(&x.to_le_bytes());
        *pos += 4;
    }
}

fn groups(n: u32) -> u32 {
    n.div_ceil(8)
}

fn pass_entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::COMPUTE, ty, count: None }
}

fn tex_ty(filterable: bool) -> wgpu::BindingType {
    wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }
}

fn storage_ty(format: wgpu::TextureFormat) -> wgpu::BindingType {
    wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format, view_dimension: wgpu::TextureViewDimension::D2 }
}

fn make_img(device: &wgpu::Device, w: u32, h: u32) -> Img {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("onesim-glass-scratch"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: SCRATCH,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    Img { w, h, _tex: tex, view }
}

impl GlassGpu {
    /// Compile the pipelines. `Err` carries the validation message (the caller falls back to the CPU backdrop path).
    pub async fn new(device: &wgpu::Device) -> Result<Self, String> {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let uniform_ty = |dynamic: bool, size: u64| wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: dynamic,
            min_binding_size: NonZeroU64::new(size),
        };
        let bgl_pass = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("onesim-glass-pass"),
            entries: &[pass_entry(0, uniform_ty(true, P_SIZE)), pass_entry(1, tex_ty(false)), pass_entry(2, storage_ty(SCRATCH))],
        });
        let bgl_comp = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("onesim-glass-composite"),
            entries: &[
                pass_entry(0, uniform_ty(false, C_SIZE)),
                pass_entry(1, tex_ty(false)),
                pass_entry(2, tex_ty(true)),
                pass_entry(3, tex_ty(true)),
                pass_entry(4, tex_ty(true)),
                pass_entry(5, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }),
                pass_entry(6, storage_ty(wgpu::TextureFormat::Rgba8Unorm)),
                pass_entry(7, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            ],
        });
        let layout = |bgl: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(bgl)], immediate_size: 0 })
        };
        let (pl_pass, pl_comp) = (layout(&bgl_pass), layout(&bgl_comp));
        let m_pass = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("glass-passes"), source: wgpu::ShaderSource::Wgsl(PASSES.into()) });
        let m_comp = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("glass-composite"), source: wgpu::ShaderSource::Wgsl(COMPOSITE.into()) });
        let pipe = |l: &wgpu::PipelineLayout, m: &wgpu::ShaderModule, entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(l),
                module: m,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let pipes = Pipes {
            snapshot: pipe(&pl_pass, &m_pass, "snapshot"),
            edge_down: pipe(&pl_pass, &m_pass, "edge_down"),
            blur_h: pipe(&pl_pass, &m_pass, "blur_h"),
            blur_v: pipe(&pl_pass, &m_pass, "blur_v"),
            shadow_cov: pipe(&pl_pass, &m_pass, "shadow_cov"),
            gauss_h: pipe(&pl_pass, &m_pass, "gauss_h"),
            gauss_v: pipe(&pl_pass, &m_pass, "gauss_v"),
            composite: pipe(&pl_comp, &m_comp, "main"),
        };
        if let Some(e) = scope.pop().await {
            return Err(format!("glass shaders: {e}"));
        }
        let stride = (device.limits().min_uniform_buffer_offset_alignment as u64).max(P_SIZE).next_power_of_two();
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("onesim-glass-slots"),
            size: stride * SLOTS,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("onesim-glass-linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let comp = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("onesim-glass-composite"),
            size: C_SIZE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ok(Self {
            pipes,
            bgl_pass,
            bgl_comp,
            linear_sampler,
            stride,
            uniform,
            comp,
            slots: Vec::new(),
            params_cpu: Vec::new(),
            jobs: Vec::new(),
            scratch: None,
        })
    }

    fn pass_bg(&self, device: &wgpu::Device, src: &wgpu::TextureView, dst: &wgpu::TextureView) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("onesim-glass-pass"),
            layout: &self.bgl_pass,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &self.uniform, offset: 0, size: NonZeroU64::new(P_SIZE) }),
                },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(src) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(dst) },
            ],
        })
    }

    fn comp_bg(
        &self,
        f: &Surfaces,
        a: &wgpu::TextureView,
        h0: &wgpu::TextureView,
        o0: &wgpu::TextureView,
        params: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        f.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("onesim-glass-composite"),
            layout: &self.bgl_comp,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &self.comp, offset: 0, size: NonZeroU64::new(C_SIZE) }),
                },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(f.acc_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(a) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(h0) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(o0) },
                wgpu::BindGroupEntry { binding: 5, resource: params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(f.target_view) },
                wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::Sampler(&self.linear_sampler) },
            ],
        })
    }

    /// Make the scratch textures at least `need` = [(w, h) of A/B, of H0/H1, of O0/O1] and bind them to this frame.
    fn ensure(&mut self, f: &Surfaces, need: [(u32, u32); 3], params_need: u64) -> Result<(), String> {
        let max = f.device.limits().max_texture_dimension_2d;
        let up = |v: u32| if v == 0 { 0 } else { v.div_ceil(64) * 64 };
        let have = self
            .scratch
            .as_ref()
            .map_or([(0, 0); 3], |s| [(s.a.w, s.a.h), (s.h0.w, s.h0.h), (s.o0.w, s.o0.h)]);
        let dims = [
            (have[0].0.max(up(need[0].0)), have[0].1.max(up(need[0].1))),
            (have[1].0.max(up(need[1].0)), have[1].1.max(up(need[1].1))),
            (have[2].0.max(up(need[2].0)), have[2].1.max(up(need[2].1))),
        ];
        if dims.iter().any(|&(w, h)| w > max || h > max) {
            return Err(format!("glass scratch {dims:?} exceeds the texture limit {max}"));
        }
        let max_params = f.device.limits().max_storage_buffer_binding_size;
        if params_need > max_params {
            return Err(format!("glass composite data needs {params_need} bytes, device limit is {max_params}"));
        }
        if let Some(mut s) = self.scratch.take() {
            let gen_changed = s.gen != f.gen;
            let a_grew = dims[0] != have[0];
            let h_grew = dims[1] != have[1];
            let o_grew = dims[2] != have[2];
            let params_grew = params_need > s.params_cap;
            if !gen_changed && !a_grew && !h_grew && !o_grew && !params_grew {
                self.scratch = Some(s);
                return Ok(());
            }
            if a_grew {
                let (w, h) = (dims[0].0.max(1), dims[0].1.max(1));
                s.a = make_img(f.device, w, h);
                s.b = make_img(f.device, w, h);
                s.a_b = self.pass_bg(f.device, &s.a.view, &s.b.view);
                s.b_a = self.pass_bg(f.device, &s.b.view, &s.a.view);
            }
            if h_grew {
                let (w, h) = (dims[1].0.max(1), dims[1].1.max(1));
                s.h0 = make_img(f.device, w, h);
                s.h1 = make_img(f.device, w, h);
                s.h0_h1 = self.pass_bg(f.device, &s.h0.view, &s.h1.view);
                s.h1_h0 = self.pass_bg(f.device, &s.h1.view, &s.h0.view);
            }
            if o_grew {
                let (w, h) = (dims[2].0.max(1), dims[2].1.max(1));
                s.o0 = make_img(f.device, w, h);
                s.o1 = make_img(f.device, w, h);
                s.o0_o1 = self.pass_bg(f.device, &s.o0.view, &s.o1.view);
                s.o1_o0 = self.pass_bg(f.device, &s.o1.view, &s.o0.view);
            }
            if gen_changed || a_grew {
                s.acc_a = self.pass_bg(f.device, f.acc_view, &s.a.view);
            }
            if a_grew || h_grew {
                s.a_h0 = self.pass_bg(f.device, &s.a.view, &s.h0.view);
            }
            if a_grew || o_grew {
                s.a_o0 = self.pass_bg(f.device, &s.a.view, &s.o0.view);
            }
            if params_grew {
                let params_cap = params_need.max(s.params_cap).next_power_of_two().min(max_params);
                s.params = f.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("onesim-glass-params"),
                    size: params_cap,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                s.params_cap = params_cap;
            }
            s.comp = self.comp_bg(f, &s.a.view, &s.h0.view, &s.o0.view, &s.params);
            s.gen = f.gen;
            self.scratch = Some(s);
            return Ok(());
        }
        // Unused pairs stay 1x1.
        let d = |i: usize| (dims[i].0.max(1), dims[i].1.max(1));
        let (a, b) = (make_img(f.device, d(0).0, d(0).1), make_img(f.device, d(0).0, d(0).1));
        let (h0, h1) = (make_img(f.device, d(1).0, d(1).1), make_img(f.device, d(1).0, d(1).1));
        let (o0, o1) = (make_img(f.device, d(2).0, d(2).1), make_img(f.device, d(2).0, d(2).1));
        let params_cap = params_need.next_power_of_two().min(max_params);
        let params = f.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("onesim-glass-params"),
            size: params_cap,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let comp = self.comp_bg(f, &a.view, &h0.view, &o0.view, &params);
        let bg = |s: &wgpu::TextureView, d: &wgpu::TextureView| self.pass_bg(f.device, s, d);
        let s = Scratch {
            gen: f.gen,
            acc_a: bg(f.acc_view, &a.view),
            a_b: bg(&a.view, &b.view),
            b_a: bg(&b.view, &a.view),
            a_h0: bg(&a.view, &h0.view),
            h0_h1: bg(&h0.view, &h1.view),
            h1_h0: bg(&h1.view, &h0.view),
            a_o0: bg(&a.view, &o0.view),
            o0_o1: bg(&o0.view, &o1.view),
            o1_o0: bg(&o1.view, &o0.view),
            comp,
            params_cap,
            params,
            a,
            b,
            h0,
            h1,
            o0,
            o1,
        };
        self.scratch = Some(s);
        Ok(())
    }

    fn slot(&mut self, i: Ints, f: Floats) -> u32 {
        let off = self.slots.len() as u64;
        assert!(off / self.stride < SLOTS, "glass slot overflow");
        put_i(&mut self.slots, &i);
        put_f(&mut self.slots, &f);
        self.slots.resize((off + self.stride) as usize, 0);
        off as u32
    }

    /// Composite one backdrop op onto the frame: optionally copies `target` to `acc` first (`copy_to_acc`), reads
    /// `acc`, writes `target` (and, with `copy_back`, copies the touched result back to `acc` for whatever reads it
    /// next). `clips` are the open ancestor clips (device px).
    pub fn encode(&mut self, fr: &Surfaces, bd: &Backdrop, clips: &[RRect], dl: &DisplayList, copy_to_acc: bool, copy_back: bool) -> Result<(), String> {
        let (s, dark, ios) = (dl.scale, dl.dark, dl.ios);
        let (pw, ph) = fr.size;
        let opacity = bd.opacity;

        // Glass: parameters, shape, union bounds and the snapshot rectangle.
        let glass = bd.glass.as_ref().filter(|(gs, ..)| gs.variant != GlassVariant::Identity).map(|(gs, sh, halo_r, members, merge_k)| {
            let p = g::spec_params(gs, dark, ios);
            let r = sh.r.min(sh.w / 2.0).min(sh.h / 2.0).max(0.0);
            let shape = g::Shape { x: sh.x, y: sh.y, w: sh.w, h: sh.h, r, ellipse: gs.ellipse };
            let (mut bx0, mut by0, mut bx1, mut by1) = (shape.x, shape.y, shape.x + shape.w, shape.y + shape.h);
            for m in *members {
                bx0 = bx0.min(m.shape.x);
                by0 = by0.min(m.shape.y);
                bx1 = bx1.max(m.shape.x + m.shape.w);
                by1 = by1.max(m.shape.y + m.shape.h);
            }
            let bridge_pad = if members.is_empty() { 0.0 } else { (*merge_k * 0.35).ceil() };
            let skip_blur = !p.mirror && (p.sigma * s <= 0.35);
            let snap = g::snapshot_rect_bounds(bx0, by0, bx1, by1, bridge_pad, s, &p, pw, ph);
            (*gs, p, shape, *halo_r, *members, *merge_k, (bx0, by0, bx1, by1), bridge_pad, skip_blur, snap)
        });
        let halo = glass.as_ref().filter(|(_, p, ..)| p.sh_a > 0.0).map(|(gs, p, shape, halo_r, ..)| {
            let rgba = [0, 0, 0, u8c(p.sh_a * opacity)];
            ShadowPlan::new((shape.x, shape.y, shape.w, shape.h), *halo_r, gs.ellipse, p.sh_sigma * s, 0.0, p.sh_dy * s, rgba)
        });
        let own = bd.shadow.as_ref().map(|sd| {
            let c = sd.color;
            let rgba = [u8c(c.r), u8c(c.g), u8c(c.b), u8c(c.a)];
            ShadowPlan::new((sd.shape.x, sd.shape.y, sd.shape.w, sd.shape.h), sd.shape.r, false, sd.sigma, sd.dx, sd.dy, rgba)
        });
        let edge = bd.edge;
        let edge_f = (s.round() as u32).max(1);
        let edge_rows = edge.map_or(0, |e| g::edge_rows(&e, s, ph as usize) as u32);
        let (ebw, ebh) = (pw.div_ceil(edge_f), edge_rows.div_ceil(edge_f));

        let glass_members = glass.as_ref().map_or(&[][..], |g| g.4);
        let a_need = match (&glass, edge) {
            (Some((_, _, _, _, _, _, _, _, false, snap)), _) => (snap.2 as u32, snap.3 as u32),
            (_, Some(_)) => (ebw, ebh),
            _ => (0, 0),
        };
        let params_need = (clips.len() as u64 * 2 + glass_members.len() as u64 * 3 + u64::from(edge_rows)).max(1) * 16;
        self.ensure(fr, [a_need, halo.as_ref().map_or((0, 0), |h| (h.gw, h.gh)), own.as_ref().map_or((0, 0), |h| (h.gw, h.gh))], params_need)?;

        // Dispatch region (page px), clipped to the frame.
        let mut rect = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        let mut grow = |r: (i32, i32, i32, i32)| rect = (rect.0.min(r.0), rect.1.min(r.1), rect.2.max(r.2), rect.3.max(r.3));
        if let Some((_, p, _, _, _, _, (bx0, by0, bx1, by1), bridge_pad, _, _)) = &glass {
            let pad = 1 + (p.outline_w * s).ceil() as i32 + *bridge_pad as i32;
            grow((bx0.floor() as i32 - pad, by0.floor() as i32 - pad, bx1.ceil() as i32 + pad, by1.ceil() as i32 + pad));
        }
        if let Some(h) = &halo {
            grow(h.rect());
        }
        if let Some(o) = &own {
            grow(o.rect());
        }
        if edge.is_some() {
            grow((0, 0, pw as i32, edge_rows as i32));
        }
        let (rx0, ry0, rx1, ry1) = (rect.0.max(0), rect.1.max(0), rect.2.min(pw as i32), rect.3.min(ph as i32));
        if rx1 <= rx0 || ry1 <= ry0 {
            if copy_to_acc && copy_back {
                let mut enc = fr.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("onesim-accumulate") });
                enc.copy_texture_to_texture(
                    fr.target.as_image_copy(),
                    fr.acc.as_image_copy(),
                    wgpu::Extent3d { width: pw, height: ph, depth_or_array_layers: 1 },
                );
                fr.queue.submit([enc.finish()]);
            }
            return Ok(());
        }

        self.slots.clear();
        self.jobs.clear();
        let radii_job = |this: &mut Self, radii: [usize; 3], w: u32, h: u32| {
            for r in radii {
                let i = [[w as i32, h as i32, r as i32, 0], [0; 4], [0; 4], [0; 4]];
                let o = this.slot(i, [[0.0; 4]; 4]);
                this.jobs.push((Job::BlurH, o, (w, h)));
                let o = this.slot(i, [[0.0; 4]; 4]);
                this.jobs.push((Job::BlurV, o, (w, h)));
            }
        };

        // Glass snapshot + blur (skipped when blur sigma <= 0.35px and not mirrored), or the edge band.
        if let Some((_, p, _, _, _, _, bounds, _, false, snap)) = &glass {
            let (x0, y0, w, h) = (snap.0, snap.1, snap.2 as u32, snap.3 as u32);
            let (lo_x, lo_y) = (bounds.0.round() as i32, bounds.1.round() as i32);
            let hi = |v: f32, lo: i32| (v.round() as i32).max(lo + 1);
            let i = [[x0, y0, w as i32, h as i32], [lo_x, hi(bounds.2, lo_x), lo_y, hi(bounds.3, lo_y)], [p.mirror as i32, 0, 0, 0], [0; 4]];
            let o = self.slot(i, [[0.0; 4]; 4]);
            self.jobs.push((Job::Snapshot, o, (w, h)));
            radii_job(self, g::box_radii(p.sigma * s), w, h);
        } else if let Some(e) = edge {
            let i = [[ebw as i32, ebh as i32, edge_f as i32, edge_rows as i32], [pw as i32, ph as i32, 0, 0], [0; 4], [0; 4]];
            let o = self.slot(i, [[0.0; 4]; 4]);
            self.jobs.push((Job::EdgeDown, o, (ebw, ebh)));
            radii_job(self, g::box_radii(g::EDGE_SIGMA * s / edge_f as f32), ebw, ebh);
            let _ = e;
        }
        for (plan, which) in [(&halo, Which::H), (&own, Which::O)] {
            let Some(sp) = plan else { continue };
            let k = if sp.f > 1 { 4 } else { 1 };
            let i = [[sp.gw as i32, sp.gh as i32, sp.f, k], [0; 4], [0; 4], [0; 4]];
            let f = [[sp.gx0 as f32, sp.gy0 as f32, sp.shape[0], sp.shape[1]], [sp.shape[2], sp.shape[3], sp.r, if sp.ellipse { 1.0 } else { 0.0 }], [0.0; 4], [0.0; 4]];
            let o = self.slot(i, f);
            self.jobs.push((Job::ShadowCov(which), o, (sp.gw, sp.gh)));
            let r = (sp.sigma_cells * 3.0).ceil() as i32;
            let inv_2s2 = 1.0 / (2.0 * sp.sigma_cells * sp.sigma_cells);
            let a = (-inv_2s2).exp();
            let a2 = a * a;
            let mut sum = 1.0_f64;
            for k in 1..=r {
                sum += 2.0 * (-f64::from(k * k) * f64::from(inv_2s2)).exp();
            }
            let inv_sum = (1.0 / sum) as f32;
            let i = [[sp.gw as i32, sp.gh as i32, r, 0], [0; 4], [0; 4], [0; 4]];
            let f = [[sp.sigma_cells, a, a2, inv_sum], [0.0; 4], [0.0; 4], [0.0; 4]];
            let o = self.slot(i, f);
            self.jobs.push((Job::GaussH(which), o, (sp.gw, sp.gh)));
            let o = self.slot(i, f);
            self.jobs.push((Job::GaussV(which), o, (sp.gw, sp.gh)));
        }

        // Composite uniform.
        let skip_blur = glass.as_ref().is_some_and(|g| g.8);
        let leader_ellipse = glass.as_ref().is_some_and(|g| g.0.ellipse);
        let flags = halo.is_some() as i32
            | (glass.is_some() as i32) << 1
            | (own.is_some() as i32) << 2
            | (edge.is_some() as i32) << 3
            | (skip_blur as i32) << 4
            | (leader_ellipse as i32) << 5;
        let (snap, shape, p, gs, merge_k) = match &glass {
            Some((gs, p, shape, _, _, merge_k, _, _, _, snap)) => (*snap, [shape.x, shape.y, shape.w, shape.h, shape.r], Some(*p), Some(*gs), *merge_k),
            None => ((0, 0, 1, 1), [0.0; 5], None, None, 0.0),
        };
        let pr = p.unwrap_or_else(|| g::params(GlassVariant::Regular, dark, ios));
        let shift_tint = |t: Option<Color>| match t {
            Some(t) => {
                let sh = pr.tint_shift * 255.0;
                ([(t.r * 255.0 + sh).clamp(0.0, 255.0), (t.g * 255.0 + sh).clamp(0.0, 255.0), (t.b * 255.0 + sh).clamp(0.0, 255.0)], t.a)
            }
            None => ([0.0; 3], 0.0),
        };
        let (tint, tint_a) = shift_tint(gs.and_then(|gs| gs.tint));
        let shimmer = gs
            .and_then(|gs| gs.shimmer)
            .map_or([0.0; 4], |[tx, ty, intensity, radius]| [tx * s, ty * s, intensity, radius * s]);
        let hp = halo.as_ref();
        let op = own.as_ref();
        let (ep, ec) = (edge_f as i32, edge.map_or([0.0; 3], |e| [e.color.r * 255.0, e.color.g * 255.0, e.color.b * 255.0]));
        let mut c = [0u8; C_SIZE as usize];
        let mut c_pos = 0;
        put_i_slice(
            &mut c,
            &mut c_pos,
            &[
                [rx0, ry0, rx1 - rx0, ry1 - ry0],
                [flags, clips.len() as i32, snap.2 as i32, snap.3 as i32],
                [snap.0, snap.1, edge_rows as i32, ep],
                hp.map_or([0; 4], |h| [h.gx0, h.gy0, h.gw as i32, h.gh as i32]),
                op.map_or([0; 4], |h| [h.gx0, h.gy0, h.gw as i32, h.gh as i32]),
                [hp.map_or(1, |h| h.f), op.map_or(1, |h| h.f), ebw as i32, ebh as i32],
                [glass_members.len() as i32, 0, 0, 0],
            ],
        );
        let sh4 = |h: Option<&ShadowPlan>| h.map_or([0.0; 4], |h| [h.rgb[0], h.rgb[1], h.rgb[2], h.alpha]);
        put_f_slice(
            &mut c,
            &mut c_pos,
            &[
                [shape[0], shape[1], shape[2], shape[3]],
                [shape[4], pr.lens_d * s, 0.0, (pr.rim_w * s).max(1.0)],
                [pr.sat, pr.mul, pr.add * 255.0, pr.rim_a],
                [pr.rim_dir, opacity, tint_a, if pr.rim_vertical { 1.0 } else { 0.0 }],
                [tint[0], tint[1], tint[2], pr.outline_a],
                sh4(hp),
                sh4(op),
                [ec[0], ec[1], ec[2], pr.outline_w * s],
                [pr.bevel_w * s, pr.ior, pr.dispersion, pr.sharp_rim],
                [pr.magnify, pr.inner_edge_a, merge_k, if dark { 1.0 } else { 0.0 }],
                shimmer,
            ],
        );
        debug_assert_eq!(c_pos as u64, C_SIZE);
        fr.queue.write_buffer(&self.comp, 0, &c);
        fr.queue.write_buffer(&self.uniform, 0, &self.slots);
        self.params_cpu.clear();
        for cl in clips {
            put_f(&mut self.params_cpu, &[[cl.x, cl.y, cl.w, cl.h], [cl.r, 0.0, 0.0, 0.0]]);
        }
        for gm in glass_members {
            let mr = gm.shape.r.min(gm.shape.w * 0.5).min(gm.shape.h * 0.5).max(0.0);
            let (mt, mta) = shift_tint(gm.tint);
            put_f(
                &mut self.params_cpu,
                &[
                    [gm.shape.x, gm.shape.y, gm.shape.w, gm.shape.h],
                    [mr, gm.opacity, if gm.ellipse { 1.0 } else { 0.0 }, 0.0],
                    [mt[0], mt[1], mt[2], mta],
                ],
            );
        }
        if let Some(e) = edge {
            for y in 0..edge_rows as usize {
                put_f(&mut self.params_cpu, &[g::edge_row(&e, y, s, ios)]);
            }
        }
        let Some(sc) = self.scratch.as_ref() else { return Err("glass scratch missing".into()) };
        if !self.params_cpu.is_empty() {
            fr.queue.write_buffer(&sc.params, 0, &self.params_cpu);
        }
        let mut enc = fr.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("onesim-glass") });
        if copy_to_acc {
            enc.copy_texture_to_texture(
                fr.target.as_image_copy(),
                fr.acc.as_image_copy(),
                wgpu::Extent3d { width: pw, height: ph, depth_or_array_layers: 1 },
            );
        }
        {
            let mut cp = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("onesim-glass"), timestamp_writes: None });
            for (job, off, (w, h)) in &self.jobs {
                let (pipe, bg) = match job {
                    Job::Snapshot => (&self.pipes.snapshot, &sc.acc_a),
                    Job::EdgeDown => (&self.pipes.edge_down, &sc.acc_a),
                    Job::BlurH => (&self.pipes.blur_h, &sc.a_b),
                    Job::BlurV => (&self.pipes.blur_v, &sc.b_a),
                    Job::ShadowCov(Which::H) => (&self.pipes.shadow_cov, &sc.a_h0),
                    Job::ShadowCov(_) => (&self.pipes.shadow_cov, &sc.a_o0),
                    Job::GaussH(Which::H) => (&self.pipes.gauss_h, &sc.h0_h1),
                    Job::GaussH(_) => (&self.pipes.gauss_h, &sc.o0_o1),
                    Job::GaussV(Which::H) => (&self.pipes.gauss_v, &sc.h1_h0),
                    Job::GaussV(_) => (&self.pipes.gauss_v, &sc.o1_o0),
                };
                cp.set_pipeline(pipe);
                cp.set_bind_group(0, bg, &[*off]);
                cp.dispatch_workgroups(groups(*w), groups(*h), 1);
            }
            cp.set_pipeline(&self.pipes.composite);
            cp.set_bind_group(0, &sc.comp, &[]);
            cp.dispatch_workgroups(groups((rx1 - rx0) as u32), groups((ry1 - ry0) as u32), 1);
        }
        if copy_back {
            let origin = wgpu::Origin3d { x: rx0 as u32, y: ry0 as u32, z: 0 };
            enc.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo { texture: fr.target, mip_level: 0, origin, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyTextureInfo { texture: fr.acc, mip_level: 0, origin, aspect: wgpu::TextureAspect::All },
                wgpu::Extent3d { width: (rx1 - rx0) as u32, height: (ry1 - ry0) as u32, depth_or_array_layers: 1 },
            );
        }
        fr.queue.submit([enc.finish()]);
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Which {
    H,
    O,
}

#[derive(Clone, Copy)]
enum Job {
    Snapshot,
    EdgeDown,
    BlurH,
    BlurV,
    ShadowCov(Which),
    GaussH(Which),
    GaussV(Which),
}
