use flashtruth_core::*;
use std::time::{Duration, Instant};
use wgpu::util::DeviceExt;
fn enumerate() -> Vec<wgpu::Adapter> {
    fn probe(backends: wgpu::Backends) -> Vec<wgpu::Adapter> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backends;
        let instance = wgpu::Instance::new(desc);
        pollster::block_on(instance.enumerate_adapters(backends))
    }
    // EGL can fail during initialization on a virtual display. Avoid opening
    // it when Vulkan is usable, but retain GL on GL-only systems.
    #[cfg(target_os = "linux")]
    if std::env::var_os("LIBGL_ALWAYS_SOFTWARE").is_some_and(|v| v == "1" || v == "true")
        || (std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none())
    {
        let primary = probe(wgpu::Backends::PRIMARY);
        if !primary.is_empty() {
            return primary;
        }
    }
    std::panic::catch_unwind(|| probe(wgpu::Backends::all()))
        .unwrap_or_else(|_| probe(wgpu::Backends::PRIMARY))
}
pub fn adapters(memory: &[hardware::GpuMemory]) -> Vec<hardware::Adapter> {
    enumerate()
        .iter()
        .map(|a| {
            let i = a.get_info();
            hardware::Adapter {
                name: i.name,
                backend: format!("{:?}", i.backend),
                device_type: format!("{:?}", i.device_type),
                driver: format!("{} {}", i.driver, i.driver_info),
                features: format!("{:?}", a.features()),
                memory_bytes: memory
                    .iter()
                    .find(|m| m.vendor == i.vendor && m.device == i.device)
                    .and_then(|m| m.dedicated_bytes),
            }
        })
        .collect()
}
fn wait(device: &wgpu::Device) -> Result<()> {
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(15)),
        })
        .map_err(|e| Error::Gpu(e.to_string()))?;
    Ok(())
}
fn mapped(device: &wgpu::Device, buffer: &wgpu::Buffer) -> Result<Vec<u8>> {
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    wait(device)?;
    rx.recv_timeout(Duration::from_secs(15))
        .map_err(|e| Error::Gpu(e.to_string()))?
        .map_err(|e| Error::Gpu(e.to_string()))?;
    let bytes = buffer
        .slice(..)
        .get_mapped_range()
        .map_err(|e| Error::Gpu(e.to_string()))?
        .to_vec();
    buffer.unmap();
    Ok(bytes)
}
struct Timestamps {
    query: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
}
impl Timestamps {
    fn new(d: &wgpu::Device) -> Self {
        Self {
            query: d.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("GPU time"),
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            }),
            resolve: d.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 16,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            read: d.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 16,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
        }
    }
    fn resolve(&self, e: &mut wgpu::CommandEncoder) {
        e.resolve_query_set(&self.query, 0..2, &self.resolve, 0);
        e.copy_buffer_to_buffer(&self.resolve, 0, &self.read, 0, 16);
    }
    fn seconds(&self, d: &wgpu::Device, q: &wgpu::Queue) -> Result<f64> {
        let b = mapped(d, &self.read)?;
        let a = u64::from_le_bytes(
            b[..8]
                .try_into()
                .map_err(|_| Error::Gpu("timestamp length".into()))?,
        );
        let z = u64::from_le_bytes(
            b[8..16]
                .try_into()
                .map_err(|_| Error::Gpu("timestamp length".into()))?,
        );
        Ok(z.saturating_sub(a) as f64 * q.get_timestamp_period() as f64 / 1e9)
    }
}
pub fn run(j: &Job, cancel: &Cancellation, emit: &mut dyn FnMut(Event)) -> Result<BenchmarkResult> {
    emit(Event::Phase(
        "Initializing selected GPU and compiling WGSL".into(),
    ));
    let adapters = enumerate();
    let adapter = if let Some(key) = &j.config.adapter_key {
        adapters.iter().find(|a| {
            let i = a.get_info();
            format!("{:?}|{}", i.backend, i.name) == *key
        })
    } else {
        adapters.get(j.config.adapter)
    }
    .ok_or_else(|| Error::Unsupported("selected GPU adapter is unavailable".into()))?;
    let info = adapter.get_info();
    let timestamps = adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY)
        && !matches!(
            j.test,
            Test::GpuUpload | Test::GpuDownload | Test::VramIntegrity
        );
    if j.test == Test::GpuFp16 && !adapter.features().contains(wgpu::Features::SHADER_F16) {
        return Err(Error::Unsupported(
            "FP16 shader arithmetic is unavailable on selected adapter".into(),
        ));
    }
    let mut features = if timestamps {
        wgpu::Features::TIMESTAMP_QUERY
    } else {
        wgpu::Features::empty()
    };
    if j.test == Test::GpuFp16 {
        features |= wgpu::Features::SHADER_F16;
    }
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("FlashTruth benchmark"),
        required_features: features,
        ..Default::default()
    }))
    .map_err(|e| Error::Gpu(e.to_string()))?;
    let stamps = if timestamps {
        Some(Timestamps::new(&device))
    } else {
        None
    };
    let mut r = if j.test == Test::VramIntegrity {
        integrity(j, cancel, emit, &device, &queue, &info)?
    } else if j.test == Test::GpuGraphics {
        graphics(j, cancel, emit, &device, &queue, stamps.as_ref())?
    } else if matches!(j.test, Test::GpuUpload | Test::GpuDownload) {
        transfers(j, cancel, emit, &device, &queue)?
    } else {
        compute(j, cancel, emit, &device, &queue, stamps.as_ref())?
    };
    r.implementation = format!(
        "{} · {:?} · {:?}; {}",
        info.name,
        info.backend,
        info.device_type,
        if timestamps {
            "GPU pass timestamps"
        } else {
            "host submission to completion timing"
        }
    );
    if info.device_type == wgpu::DeviceType::Cpu {
        r.limitations.push("SOFTWARE RENDERING ADAPTER: these results measure a CPU based graphics implementation.".into());
    }
    r.limitations.push("One GPU batch in flight. Host fallback timing includes command submission and synchronization. Timestamp timing covers only the GPU pass, excluding uploads, readback and host overhead.".into());
    Ok(r)
}
fn compute(
    j: &Job,
    cancel: &Cancellation,
    emit: &mut dyn FnMut(Event),
    d: &wgpu::Device,
    q: &wgpu::Queue,
    stamps: Option<&Timestamps>,
) -> Result<BenchmarkResult> {
    let count = 262144usize;
    let source: Vec<f32> = (0..count).map(|i| (i % 251) as f32 / 251.).collect();
    let input = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Input"),
        contents: bytemuck::cast_slice(&source),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let output = d.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Output"),
        size: (count * 4) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let read = d.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Validation"),
        size: (count * 4) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Compute workloads v1"),
        source: wgpu::ShaderSource::Wgsl(
            if j.test == Test::GpuFp16 {
                include_str!("../../../shaders/fp16.wgsl")
            } else {
                include_str!("../../../shaders/compute.wgsl")
            }
            .into(),
        ),
    });
    let entry = match j.test {
        Test::GpuBandwidth => "bandwidth",
        Test::GpuReduction => "reduction",
        Test::GpuMatrix => "matrix",
        _ => "arithmetic",
    };
    let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(entry),
        layout: None,
        module: &shader,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    });
    let bind = d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: input.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: output.as_entire_binding(),
            },
        ],
    });
    let expected: Vec<f32> = if j.test == Test::GpuFp16 {
        vec![0.5; count]
    } else if j.test == Test::GpuMatrix {
        (0..128 * 128)
            .map(|i| {
                (0..128)
                    .map(|k| source[i / 128 * 128 + k] * source[k * 128 + i % 128])
                    .sum()
            })
            .collect()
    } else if j.test == Test::GpuReduction {
        source.chunks(256).map(|c| c.iter().sum()).collect()
    } else if j.test == Test::GpuBandwidth {
        source.clone()
    } else {
        source
            .iter()
            .map(|&v| {
                let mut x = v;
                for _ in 0..128 {
                    x = x * 0.9999 + 0.0001;
                }
                x
            })
            .collect()
    };
    let unit = if j.test == Test::GpuBandwidth {
        "GB/s"
    } else {
        "GFLOPS"
    };
    let r = crate::measure(
        || {
            let mut encoder = d.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some(entry),
                    timestamp_writes: stamps.map(|s| wgpu::ComputePassTimestampWrites {
                        query_set: &s.query,
                        beginning_of_pass_write_index: Some(0),
                        end_of_pass_write_index: Some(1),
                    }),
                });
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &bind, &[]);
                pass.dispatch_workgroups(
                    if j.test == Test::GpuMatrix {
                        64
                    } else {
                        count as u32 / 256
                    },
                    1,
                    1,
                );
            }
            if let Some(s) = stamps {
                s.resolve(&mut encoder);
            }
            let now = Instant::now();
            q.submit([encoder.finish()]);
            wait(d)?;
            let host = now.elapsed().as_secs_f64();
            let elapsed = if let Some(s) = stamps {
                s.seconds(d, q)?
            } else {
                host
            };
            let mut encoder = d.create_command_encoder(&Default::default());
            encoder.copy_buffer_to_buffer(&output, 0, &read, 0, (count * 4) as u64);
            q.submit([encoder.finish()]);
            let bytes = mapped(d, &read)?;
            let values: &[f32] = bytemuck::cast_slice(&bytes);
            if values
                .iter()
                .zip(&expected)
                .any(|(a, b)| !a.is_finite() || (a - b).abs() > 0.001 * b.abs().max(1.))
            {
                return Err(Error::Validation("GPU compute mismatch".into()));
            }
            let amount = match j.test {
                Test::GpuBandwidth => (count * 8) as f64 / 1e9,
                Test::GpuReduction => (count - count / 256) as f64 / 1e9,
                Test::GpuMatrix => 2. * 128_f64.powi(3) / 1e9,
                _ => (count * 256) as f64 / 1e9,
            };
            Ok((
                amount / elapsed.max(1e-9),
                (count * 8) as u64,
                count as u64,
                elapsed,
            ))
        },
        j,
        cancel,
        emit,
        unit,
        false,
    )?;
    Ok(r)
}
fn graphics(
    j: &Job,
    cancel: &Cancellation,
    emit: &mut dyn FnMut(Event),
    d: &wgpu::Device,
    q: &wgpu::Queue,
    stamps: Option<&Timestamps>,
) -> Result<BenchmarkResult> {
    let [width, height] = j.config.resolution;
    let extent = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let texture = |label, format, usage| {
        d.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let hdr = texture(
        "HDR scene",
        wgpu::TextureFormat::Rgba16Float,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
    );
    let final_image = texture(
        "Tone mapped scene",
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    );
    let depth = texture(
        "Depth",
        wgpu::TextureFormat::Depth32Float,
        wgpu::TextureUsages::RENDER_ATTACHMENT,
    );
    let view = hdr.create_view(&Default::default());
    let final_view = final_image.create_view(&Default::default());
    let depth_view = depth.create_view(&Default::default());
    let uniform = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Camera"),
        contents: bytemuck::cast_slice(&[0f32, width as f32 / height as f32, 0., 0.]),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });
    let material = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("Deterministic material v1"),
        size: wgpu::Extent3d {
            width: 32,
            height: 32,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut seed = j.config.seed;
    let mut material_bytes = vec![0u8; 32 * 32 * 4];
    for pixel in material_bytes.as_chunks_mut::<4>().0 {
        let v = 180 + (random(&mut seed) % 76) as u8;
        *pixel = [v, v, v, 255];
    }
    q.write_texture(
        material.as_image_copy(),
        &material_bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(128),
            rows_per_image: Some(32),
        },
        wgpu::Extent3d {
            width: 32,
            height: 32,
            depth_or_array_layers: 1,
        },
    );
    let material_view = material.create_view(&Default::default());
    let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("Linear texture sampler"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let make_pipeline = |label, source: &str, format, depth| {
        let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: depth,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        })
    };
    let pipeline = make_pipeline(
        "Truth lattice PBR",
        include_str!("../../../shaders/scene.wgsl"),
        wgpu::TextureFormat::Rgba16Float,
        Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
    );
    let post = make_pipeline(
        "Bloom and tone mapping",
        include_str!("../../../shaders/post.wgsl"),
        wgpu::TextureFormat::Rgba8Unorm,
        None,
    );
    let bind = d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&material_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    });
    let post_bind = d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &post.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    });
    let read = d.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Frame validation"),
        size: width as u64 * height as u64 * 4,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut frame = 0u32;
    let mut r = crate::measure(
        || {
            q.write_buffer(
                &uniform,
                0,
                bytemuck::cast_slice(&[frame as f32 / 120., width as f32 / height as f32, 0., 0.]),
            );
            let mut encoder = d.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Lit geometry and particles"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.02,
                                g: 0.03,
                                b: 0.04,
                                a: 1.,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: stamps.map(|s| wgpu::RenderPassTimestampWrites {
                        query_set: &s.query,
                        beginning_of_pass_write_index: Some(0),
                        end_of_pass_write_index: None,
                    }),
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &bind, &[]);
                pass.draw(0..32 * 16 * 6, 0..256);
                pass.draw(0..6, 256..2304);
            }
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Post processing"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &final_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: stamps.map(|s| wgpu::RenderPassTimestampWrites {
                        query_set: &s.query,
                        beginning_of_pass_write_index: None,
                        end_of_pass_write_index: Some(1),
                    }),
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&post);
                pass.set_bind_group(0, &post_bind, &[]);
                pass.draw(0..3, 0..1);
            }
            if let Some(s) = stamps {
                s.resolve(&mut encoder);
            }
            let now = Instant::now();
            q.submit([encoder.finish()]);
            wait(d)?;
            let host = now.elapsed().as_secs_f64();
            let elapsed = if let Some(s) = stamps {
                s.seconds(d, q)?
            } else {
                host
            };
            if frame == 0 {
                let mut e = d.create_command_encoder(&Default::default());
                e.copy_texture_to_buffer(
                    final_image.as_image_copy(),
                    wgpu::TexelCopyBufferInfo {
                        buffer: &read,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(width * 4),
                            rows_per_image: Some(height),
                        },
                    },
                    extent,
                );
                q.submit([e.finish()]);
                let pixels = mapped(d, &read)?;
                if pixels.as_chunks::<4>().0.iter().all(|p| p == &pixels[..4]) {
                    return Err(Error::Validation(
                        "GPU scene produced a uniform framebuffer".into(),
                    ));
                }
            }
            frame += 1;
            Ok((1. / elapsed.max(1e-9), 0, 1, elapsed))
        },
        j,
        cancel,
        emit,
        "FPS",
        false,
    )?;
    r.limitations.push(format!("Truth lattice v2: 256 instanced spheres (262,144 triangles), four moving lights, GGX material shading, sampled procedural texture, complete analytic sphere shadows using conservative grid candidates, 2,048 billboard particles, HDR bloom/tone mapping pass. Every sphere intersecting the light ray slab is a potential occluder; emissive billboard particles do not cast shadows. Fixed render targets and validation buffer reserve approximately {} MiB; driver overhead is additional.",width as u64*height as u64*20/MIB));
    Ok(r)
}

fn transfers(
    j: &Job,
    cancel: &Cancellation,
    emit: &mut dyn FnMut(Event),
    d: &wgpu::Device,
    q: &wgpu::Queue,
) -> Result<BenchmarkResult> {
    let size = j.config.working_set_bytes().min(64 * MIB);
    let mut seed = j.config.seed;
    let data: Vec<u32> = (0..size / 4).map(|_| random(&mut seed) as u32).collect();
    let bytes = bytemuck::cast_slice(&data);
    let buffer = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Transfer source"),
        contents: bytes,
        usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
    });
    let read = d.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Host readback"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut r = crate::measure(
        || {
            let timer = Instant::now();
            let elapsed = if j.test == Test::GpuUpload {
                q.write_buffer(&buffer, 0, bytes);
                q.submit([]);
                wait(d)?;
                timer.elapsed().as_secs_f64()
            } else {
                0.
            };
            let mut encoder = d.create_command_encoder(&Default::default());
            encoder.copy_buffer_to_buffer(&buffer, 0, &read, 0, size);
            q.submit([encoder.finish()]);
            let out = mapped(d, &read)?;
            let elapsed = if j.test == Test::GpuDownload {
                timer.elapsed().as_secs_f64()
            } else {
                elapsed
            };
            if out != bytes {
                return Err(Error::Validation("GPU transfer readback mismatch".into()));
            }
            Ok((size as f64 / 1e9 / elapsed, size, 1, elapsed))
        },
        j,
        cancel,
        emit,
        "GB/s",
        false,
    )?;
    r.limitations.push(format!("Transfer buffer {} MiB. Host monotonic timing includes staging and synchronization; download includes mapping and copying to an owned CPU buffer. Unified memory adapters do not imply PCIe transfer bandwidth.",size/MIB));
    Ok(r)
}

fn integrity(
    j: &Job,
    cancel: &Cancellation,
    emit: &mut dyn FnMut(Event),
    d: &wgpu::Device,
    q: &wgpu::Queue,
    info: &wgpu::AdapterInfo,
) -> Result<BenchmarkResult> {
    let requested = j.config.vram_mib.unwrap_or(256) * MIB;
    let mut hardware = hardware::Hardware::default();
    flashtruth_core::platform::enrich(&mut hardware);
    let budget = hardware
        .gpu_memory
        .iter()
        .find(|m| m.vendor == info.vendor && m.device == info.device)
        .and_then(|m| m.available_local_bytes);
    let limit = budget
        .map_or(256 * MIB, |b| b / 5 * 4)
        .min(hardware::available_memory() / 4);
    if requested > limit {
        return Err(Error::Safety(format!(
            "VRAM request {} MiB exceeds safe observed budget {} MiB; unknown device budgets are capped at 256 MiB",
            requested / MIB,
            limit / MIB
        )));
    }
    let chunk = requested.min(16 * MIB);
    let buffers: Vec<_> = (0..requested.div_ceil(chunk))
        .map(|i| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Integrity allocation"),
                size: (requested - i * chunk).min(chunk),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        })
        .collect();
    let read = d.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Integrity readback"),
        size: chunk,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let params = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 16,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Address dependent integrity"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../../../shaders/integrity.wgsl").into()),
    });
    let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("fill"),
        compilation_options: Default::default(),
        cache: None,
    });
    let binds: Vec<_> = buffers
        .iter()
        .map(|b| {
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: b.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: params.as_entire_binding(),
                    },
                ],
            })
        })
        .collect();
    let mut pass = 0u32;
    let mut monitor = crate::Monitor::new(j.config.thermal_limit_c);
    let mut r = crate::measure(
        || {
            let start = Instant::now();
            let pattern = [0, 0xffff_ffff, 0xaaaa_aaaa, 0x5555_5555][pass as usize % 4];
            // Fill every live allocation before validating any, to expose address aliasing.
            for (i, (buffer, bind)) in buffers.iter().zip(&binds).enumerate() {
                cancel.check()?;
                monitor.check()?;
                let base = (i as u64 * chunk / 4) as u32;
                q.write_buffer(&params, 0, bytemuck::cast_slice(&[base, pattern, 0, 0]));
                let mut e = d.create_command_encoder(&Default::default());
                {
                    let mut p = e.begin_compute_pass(&Default::default());
                    p.set_pipeline(&pipeline);
                    p.set_bind_group(0, bind, &[]);
                    p.dispatch_workgroups((buffer.size() / 4).div_ceil(256) as u32, 1, 1);
                }
                q.submit([e.finish()]);
                wait(d)?;
            }
            for (i, buffer) in buffers.iter().enumerate() {
                cancel.check()?;
                monitor.check()?;
                let mut e = d.create_command_encoder(&Default::default());
                e.copy_buffer_to_buffer(buffer, 0, &read, 0, buffer.size());
                q.submit([e.finish()]);
                let bytes = mapped(d, &read)?;
                let base = (i as u64 * chunk / 4) as u32;
                for (word, b) in bytes[..buffer.size() as usize]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .enumerate()
                {
                    let expected = (word as u32 + base)
                        .wrapping_mul(1664525)
                        .wrapping_add(1013904223)
                        ^ pattern;
                    if u32::from_le_bytes(*b) != expected {
                        return Err(Error::Validation(format!(
                            "VRAM mismatch at byte {} on pattern {pattern:#x}",
                            i as u64 * chunk + word as u64 * 4
                        )));
                    }
                }
            }
            pass = pass.wrapping_add(1);
            let elapsed = start.elapsed().as_secs_f64();
            Ok((requested as f64 / 1e9 / elapsed, requested, 1, elapsed))
        },
        j,
        cancel,
        emit,
        "verified GB/s",
        false,
    )?;
    r.metadata.insert(
        "Allocated and fully verified bytes".into(),
        requested.to_string(),
    );
    r.metadata.insert(
        "Completed pattern passes (including warm up)".into(),
        pass.to_string(),
    );
    r.limitations.push("Tests all bytes of the requested live GPU buffers using address dependent patterns and complements. Driver residency, reserved memory and physical VRAM outside these allocations cannot be verified. Timing includes readback and CPU validation; not a VRAM bandwidth score. Unknown device budget limits allocations to 256 MiB.".into());
    Ok(r)
}
