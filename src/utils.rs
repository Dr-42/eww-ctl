use std::fmt::Display;

use image::open;
use ocl::{Buffer, Device, Platform, ProQue};
use rand::Rng;

#[derive(Debug, Clone)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

impl Color {
    pub fn invert(&self) -> Color {
        Color {
            r: 255.0 - self.r,
            g: 255.0 - self.g,
            b: 255.0 - self.b,
        }
    }

    pub fn with_alpha(&self, alpha: f32) -> ColorA {
        ColorA {
            r: self.r,
            g: self.g,
            b: self.b,
            a: alpha,
        }
    }

    pub fn luminance(&self) -> f32 {
        const GAMMA: f32 = 2.4;

        const RED: f32 = 0.2126;
        const GREEN: f32 = 0.7152;
        const BLUE: f32 = 0.0722;

        fn transform(v: f32) -> f32 {
            let v = v / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(GAMMA)
            }
        }

        let r = transform(self.r);
        let g = transform(self.g);
        let b = transform(self.b);

        r * RED + g * GREEN + b * BLUE
    }
}

impl Display for Color {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "rgb({}, {}, {})", self.r, self.g, self.b)
    }
}

pub struct ColorA {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Display for ColorA {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "rgba({}, {}, {}, {})", self.r, self.g, self.b, self.a)
    }
}

/// Extract a palette of `num_centroids` colors from an image.
///
/// Uses the NVIDIA OpenCL device when one is available. If no platform or
/// device exists — or any OpenCL operation fails — it falls back to an
/// equivalent CPU k-means, so theming never dies because of a missing GPU
/// platform (the old implementation panicked with "NVIDIA platform not
/// found!").
pub fn extract_pallete(image_path: &str, num_centroids: u32, max_iterations: u32) -> Vec<Color> {
    // Load image
    let img = open(image_path).expect("Failed to open image").to_rgba8();
    let (width, height) = img.dimensions();
    let num_pixels = (width * height) as usize;

    // Convert image to flat array of RGBA pixels
    let pixels: Vec<u8> = img.as_raw().clone();

    if let Some(colors) =
        extract_pallete_opencl(&pixels, num_pixels, num_centroids, max_iterations)
    {
        return colors;
    }

    eprintln!("eww-ctl: no usable NVIDIA OpenCL platform, using CPU k-means");

    // Initialize centroids randomly (in range 0-255 for RGB channels)
    let mut rng = rand::thread_rng();
    let initial: Vec<[f32; 3]> = (0..num_centroids)
        .map(|_| {
            [
                rng.gen::<f32>() * 255.0,
                rng.gen::<f32>() * 255.0,
                rng.gen::<f32>() * 255.0,
            ]
        })
        .collect();

    kmeans_cpu(&pixels, initial, max_iterations)
        .into_iter()
        .map(|c| Color {
            r: c[0],
            g: c[1],
            b: c[2],
        })
        .collect()
}

/// GPU path. Returns `None` when no NVIDIA platform/device exists or any
/// OpenCL operation fails, so the caller can fall back to the CPU path.
fn extract_pallete_opencl(
    pixels: &[u8],
    num_pixels: usize,
    num_centroids: u32,
    max_iterations: u32,
) -> Option<Vec<Color>> {
    // OpenCL program
    let src = include_str!("../assets/kmeans.cl");
    // Platform::list() panics when the OpenCL API is unavailable (no ICD
    // installed); ocl::core::get_platform_ids() is the same call without
    // the expect, so a missing OpenCL stack falls through to the CPU path
    // instead of killing the process.
    let platform_ids = match ocl::core::get_platform_ids() {
        Ok(ids) => ids,
        Err(_) => return None,
    };
    let platform = Platform::list_from_core(platform_ids)
        .into_iter()
        .find(|p| p.name().unwrap_or_default().contains("NVIDIA"))?;

    let device = Device::first(platform).ok()?;

    // Create OpenCL context, program, and buffers
    let pro_que = ProQue::builder()
        .src(src)
        .device(device)
        .dims(num_pixels)
        .build()
        .ok()?;

    let image_buffer = Buffer::<u8>::builder()
        .queue(pro_que.queue().clone())
        .flags(ocl::flags::MEM_READ_ONLY)
        .len(pixels.len())
        .copy_host_slice(pixels)
        .build()
        .ok()?;

    // Initialize centroids randomly (in range 0-255 for RGB channels)
    let mut rng = rand::thread_rng();
    let centroids: Vec<[f32; 3]> = (0..num_centroids)
        .map(|_| {
            [
                rng.gen::<f32>() * 255.0,
                rng.gen::<f32>() * 255.0,
                rng.gen::<f32>() * 255.0,
            ]
        })
        .collect();

    let centroid_buffer = Buffer::<ocl::prm::Float3>::builder()
        .queue(pro_que.queue().clone())
        .flags(ocl::flags::MEM_READ_WRITE)
        .len(num_centroids)
        .copy_host_slice(
            &centroids
                .iter()
                .map(|c| ocl::prm::Float3::new(c[0], c[1], c[2]))
                .collect::<Vec<_>>(),
        )
        .build()
        .ok()?;

    let cluster_buffer = Buffer::<u32>::builder()
        .queue(pro_que.queue().clone())
        .flags(ocl::flags::MEM_WRITE_ONLY)
        .len(num_pixels)
        .build()
        .ok()?;

    let kernel = pro_que
        .kernel_builder("kmeans_cluster")
        .arg(&image_buffer)
        .arg(&centroid_buffer)
        .arg(&cluster_buffer)
        .arg(num_centroids)
        .arg(num_pixels as u32)
        .build()
        .ok()?;

    // Iterate to refine centroids: the kernel assigns clusters on the GPU,
    // centroids are recomputed on the host (same math as the CPU path) and
    // written back.
    let mut current = centroids;
    for _iteration in 0..max_iterations {
        // Run kernel
        unsafe {
            kernel.enq().ok()?;
        }

        pro_que.finish().ok()?;

        // Read cluster assignments back to host
        let mut raw_assignments = vec![0u32; num_pixels];
        cluster_buffer.read(&mut raw_assignments).enq().ok()?;
        let cluster_assignments: Vec<usize> =
            raw_assignments.iter().map(|&c| c as usize).collect();

        current = kmeans_update(pixels, &cluster_assignments, num_centroids);

        // Ensure the new centroids are sent to the GPU
        centroid_buffer
            .write(
                &current
                    .iter()
                    .map(|c| ocl::prm::Float3::new(c[0], c[1], c[2]))
                    .collect::<Vec<_>>(),
            )
            .enq()
            .ok()?;
    }

    Some(
        current
            .into_iter()
            .map(|c| Color {
                r: c[0],
                g: c[1],
                b: c[2],
            })
            .collect(),
    )
}

/// CPU k-means: assign every pixel to its nearest centroid (RGB euclidean
/// distance), recompute centroids as cluster means, repeat.
fn kmeans_cpu(pixels: &[u8], initial: Vec<[f32; 3]>, max_iterations: u32) -> Vec<[f32; 3]> {
    let num_pixels = pixels.len() / 4;
    let num_centroids = initial.len();
    let mut centroids = initial;
    let mut assignments = vec![0usize; num_pixels];

    for _iteration in 0..max_iterations {
        for i in 0..num_pixels {
            let (r, g, b) = (
                pixels[i * 4] as f32,
                pixels[i * 4 + 1] as f32,
                pixels[i * 4 + 2] as f32,
            );
            let mut best = 0;
            let mut best_dist = f32::MAX;
            for (c, centroid) in centroids.iter().enumerate() {
                let (dr, dg, db) = (r - centroid[0], g - centroid[1], b - centroid[2]);
                let dist = dr * dr + dg * dg + db * db;
                if dist < best_dist {
                    best_dist = dist;
                    best = c;
                }
            }
            assignments[i] = best;
        }

        centroids = kmeans_update(pixels, &assignments, num_centroids as u32);
    }

    centroids
}

/// Recompute each centroid as the mean of its cluster. Empty clusters keep
/// a zero centroid, matching the original GPU-path behavior.
fn kmeans_update(pixels: &[u8], assignments: &[usize], num_centroids: u32) -> Vec<[f32; 3]> {
    let mut new_centroids = vec![[0.0f32; 3]; num_centroids as usize];
    let mut counts = vec![0u32; num_centroids as usize];

    for (i, &cluster) in assignments.iter().enumerate() {
        new_centroids[cluster][0] += pixels[i * 4] as f32;
        new_centroids[cluster][1] += pixels[i * 4 + 1] as f32;
        new_centroids[cluster][2] += pixels[i * 4 + 2] as f32;
        counts[cluster] += 1;
    }

    for c in 0..num_centroids as usize {
        if counts[c] > 0 {
            new_centroids[c][0] /= counts[c] as f32;
            new_centroids[c][1] /= counts[c] as f32;
            new_centroids[c][2] /= counts[c] as f32;
        }
    }

    new_centroids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_kmeans_converges_to_dominant_colors() {
        // 2x2 pixels: two red, two blue. Fixed initial centroids make the
        // outcome deterministic (each centroid owns one color).
        let pixels: Vec<u8> = vec![
            255, 0, 0, 255, 255, 0, 0, 255, // red, red
            0, 0, 255, 255, 0, 0, 255, 255, // blue, blue
        ];
        let initial = vec![[200.0, 0.0, 0.0], [0.0, 0.0, 200.0]];

        let colors = kmeans_cpu(&pixels, initial, 10);

        assert_eq!(colors.len(), 2);
        let near = |c: &[f32; 3], r: f32, g: f32, b: f32| {
            (c[0] - r).abs() < 1.0 && (c[1] - g).abs() < 1.0 && (c[2] - b).abs() < 1.0
        };
        assert!(
            near(&colors[0], 255.0, 0.0, 0.0) && near(&colors[1], 0.0, 0.0, 255.0),
            "expected exact red/blue centroids, got {:?}",
            colors
        );
    }

    #[test]
    fn empty_clusters_stay_zero() {
        // All pixels red; second centroid can never win a pixel.
        let pixels: Vec<u8> = vec![255, 0, 0, 255, 255, 0, 0, 255];
        let initial = vec![[200.0, 0.0, 0.0], [0.0, 200.0, 0.0]];

        let colors = kmeans_cpu(&pixels, initial, 5);

        assert!(near_test(&colors[0], 255.0, 0.0, 0.0));
        assert_eq!(colors[1], [0.0, 0.0, 0.0]);
    }

    fn near_test(c: &[f32; 3], r: f32, g: f32, b: f32) -> bool {
        (c[0] - r).abs() < 1.0 && (c[1] - g).abs() < 1.0 && (c[2] - b).abs() < 1.0
    }
}
