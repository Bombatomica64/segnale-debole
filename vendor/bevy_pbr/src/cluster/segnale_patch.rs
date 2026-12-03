//! SEGNALE PATCH: retained GPU-clustering buffers (Segnale Debole's vendored
//! copy of `bevy_pbr` 0.20.1).
//!
//! This file, plus the hunks tagged `SEGNALE PATCH` in `cluster/mod.rs` and
//! `cluster/gpu.rs`, is the whole difference from upstream `bevy_pbr` 0.20.1.
//!
//! # What upstream does
//!
//! `prepare_clusters_for_gpu_clustering` (`cluster/gpu.rs`) builds a brand-new
//! [`ViewClusterBindings`] for every GPU-clustered view, every frame: it
//! zero-fills `cluster_count` x 32 B of offsets-and-counts and
//! `max_index_list_capacity` (>= 65536) x 4 B of index lists in CPU `Vec`s,
//! serializes both through `encase` into fresh scratch `Vec`s, then uploads them
//! with `create_buffer_with_data` into two new GPU buffers (wgpu zeroes a
//! mapped staging allocation and copies into it). That is ~384 KiB built,
//! copied ~4 times and freed per camera per frame, only to hand the GPU zeros.
//!
//! # What this patch does instead (default)
//!
//! The clustering passes only need both buffers to be zero when they start:
//! the count pass `atomicAdd`s into the offsets-and-counts, the allocation pass
//! fills in the offsets, the populate pass writes the index lists. So:
//!
//! 1. The two buffers live in [`RetainedGpuClusterBuffers`] on the view's
//!    [`ViewClusterBindings`] component, which now persists on the render-world
//!    view entity across frames. A buffer is reallocated only when the size
//!    upstream would use this frame exceeds its capacity; it never shrinks.
//! 2. Bindings cover exactly the size upstream would have allocated
//!    (`encase`'s `calculate_size_for`, i.e. `stride * max(n, 1)`), so
//!    `arrayLength()` and every binding range are unchanged.
//! 3. `cluster_on_gpu` zeroes that range on the GPU (`clear_buffer`) as its very
//!    first command for the view, before any early return, so every later read
//!    (clustering passes, lighting) sees the same bytes as upstream's fresh
//!    zero-initialized buffers.
//!
//! Not changed: CPU clustering (`prepare_clusters_for_cpu_clustering`, used on
//! WebGL2/uniform buffers, Android and the iOS simulator) never creates retained
//! bindings and behaves exactly like upstream; `ViewGpuClusteringBuffers`
//! (Z slices, scratchpad, metadata) is still rebuilt per frame as upstream.
//!
//! # A/B switch
//!
//! `SEGNALE_CLUSTER_REALLOC=1` in the environment (read once, native only)
//! selects the upstream per-frame path verbatim, so one binary can run both
//! variants. Any other value, or unset, selects the retained path.

use core::num::NonZero;

use bevy_ecs::world::Mut;
use bevy_render::{
    render_resource::{
        encase::CalculateSizeFor, BindingResource, Buffer, BufferBinding, BufferDescriptor,
        BufferUsages, CommandEncoder,
    },
    renderer::RenderDevice,
};
use tracing::trace;

use super::{
    GpuClusterOffsetsAndCountsStorage, GpuClusterableObjectIndexListsStorage, ViewClusterBindings,
    ViewClusterBuffers,
};

/// Whether `SEGNALE_CLUSTER_REALLOC=1` selected upstream's per-frame
/// reallocation of the GPU-clustering buffers. Read once; always `false` on
/// wasm32, which has no process environment (and no GPU clustering on WebGL2).
pub(crate) fn cluster_realloc_ab() -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        static REALLOC: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *REALLOC.get_or_init(|| {
            let realloc = std::env::var("SEGNALE_CLUSTER_REALLOC").is_ok_and(|v| v == "1");
            if realloc {
                tracing::info!(
                    "GPU clustering buffers: upstream per-frame realloc (SEGNALE_CLUSTER_REALLOC=1)"
                );
            } else {
                tracing::info!("GPU clustering buffers: retained across frames (SEGNALE PATCH)");
            }
            realloc
        })
    }
    #[cfg(target_arch = "wasm32")]
    {
        false
    }
}

/// The per-view index-list and offsets-and-counts storage buffers used by GPU
/// clustering, kept across frames.
pub(crate) struct RetainedGpuClusterBuffers {
    index_lists: Buffer,
    /// The bound (and cleared) size: what upstream would have allocated.
    index_lists_size: NonZero<u64>,
    offsets_and_counts: Buffer,
    /// The bound (and cleared) size: what upstream would have allocated.
    offsets_and_counts_size: NonZero<u64>,
}

impl RetainedGpuClusterBuffers {
    /// Zeroes the bound ranges on the GPU. Must be recorded before anything
    /// reads the buffers this frame.
    pub(crate) fn clear(&self, command_encoder: &mut CommandEncoder) {
        command_encoder.clear_buffer(
            &self.offsets_and_counts,
            0,
            Some(self.offsets_and_counts_size.get()),
        );
        command_encoder.clear_buffer(&self.index_lists, 0, Some(self.index_lists_size.get()));
    }

    pub(crate) fn index_lists_binding(&self) -> BindingResource<'_> {
        BindingResource::Buffer(BufferBinding {
            buffer: &self.index_lists,
            offset: 0,
            size: Some(self.index_lists_size),
        })
    }

    pub(crate) fn offsets_and_counts_binding(&self) -> BindingResource<'_> {
        BindingResource::Buffer(BufferBinding {
            buffer: &self.offsets_and_counts,
            offset: 0,
            size: Some(self.offsets_and_counts_size),
        })
    }
}

/// Creates a zero-initialized (by wgpu) storage buffer with upstream's
/// `StorageBuffer` usages.
fn create_cluster_buffer(render_device: &RenderDevice, label: &str, size: NonZero<u64>) -> Buffer {
    trace!("allocating retained {label} buffer of {size} bytes");
    render_device.create_buffer(&BufferDescriptor {
        label: Some(label),
        size: size.get(),
        usage: BufferUsages::COPY_DST | BufferUsages::STORAGE,
        mapped_at_creation: false,
    })
}

/// Grows `buffer` to at least `size` bytes; never shrinks it.
fn ensure_capacity(
    buffer: &mut Buffer,
    render_device: &RenderDevice,
    label: &str,
    size: NonZero<u64>,
) {
    if buffer.size() < size.get() {
        *buffer = create_cluster_buffer(render_device, label, size);
    }
}

const INDEX_LISTS_LABEL: &str = "clusterable object index lists (retained)";
const OFFSETS_AND_COUNTS_LABEL: &str = "cluster offsets and counts (retained)";

/// The retained-path replacement for upstream's `reserve_clusters` +
/// `reserve_indices` + `write_buffers` in `prepare_clusters_for_gpu_clustering`.
///
/// Updates the view's existing retained bindings in place and returns `None`,
/// or returns new bindings to insert when the view has none yet.
pub(crate) fn prepare_retained_view_cluster_bindings(
    existing: Option<Mut<ViewClusterBindings>>,
    render_device: &RenderDevice,
    cluster_count: usize,
    index_list_capacity: usize,
) -> Option<ViewClusterBindings> {
    // Exactly the sizes `StorageBuffer::write_buffer` gives upstream's
    // zero-filled `Vec`s of these lengths.
    let index_lists_size =
        GpuClusterableObjectIndexListsStorage::calculate_size_for(index_list_capacity as u64);
    let offsets_and_counts_size =
        GpuClusterOffsetsAndCountsStorage::calculate_size_for(cluster_count as u64);

    if let Some(mut bindings) = existing
        && let Some(retained) = bindings.segnale_retained.as_mut()
    {
        ensure_capacity(
            &mut retained.index_lists,
            render_device,
            INDEX_LISTS_LABEL,
            index_lists_size,
        );
        ensure_capacity(
            &mut retained.offsets_and_counts,
            render_device,
            OFFSETS_AND_COUNTS_LABEL,
            offsets_and_counts_size,
        );
        retained.index_lists_size = index_lists_size;
        retained.offsets_and_counts_size = offsets_and_counts_size;
        bindings.n_indices = index_list_capacity;
        bindings.n_offsets = cluster_count;
        return None;
    }

    Some(ViewClusterBindings {
        n_indices: index_list_capacity,
        n_offsets: cluster_count,
        // Empty and never written: every binding accessor checks
        // `segnale_retained` first.
        buffers: ViewClusterBuffers::storage(),
        segnale_retained: Some(RetainedGpuClusterBuffers {
            index_lists: create_cluster_buffer(render_device, INDEX_LISTS_LABEL, index_lists_size),
            index_lists_size,
            offsets_and_counts: create_cluster_buffer(
                render_device,
                OFFSETS_AND_COUNTS_LABEL,
                offsets_and_counts_size,
            ),
            offsets_and_counts_size,
        }),
    })
}

impl ViewClusterBindings {
    /// The retained GPU-clustering buffers, if this view uses them.
    pub(crate) fn segnale_retained(&self) -> Option<&RetainedGpuClusterBuffers> {
        self.segnale_retained.as_ref()
    }

    /// The (index lists, offsets and counts) bindings for the GPU clustering
    /// passes. Upstream binds the whole per-frame buffer, whose size is the
    /// written size; retained buffers bind exactly that size. `None` for
    /// uniform (CPU-clustering) bindings, which upstream skips too.
    pub(crate) fn gpu_clustering_bindings(
        &self,
    ) -> Option<(BindingResource<'_>, BindingResource<'_>)> {
        if let Some(retained) = &self.segnale_retained {
            return Some((
                retained.index_lists_binding(),
                retained.offsets_and_counts_binding(),
            ));
        }
        let ViewClusterBuffers::Storage {
            clusterable_object_index_lists,
            cluster_offsets_and_counts,
        } = &self.buffers
        else {
            return None;
        };
        Some((
            clusterable_object_index_lists.buffer()?.as_entire_binding(),
            cluster_offsets_and_counts.buffer()?.as_entire_binding(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use bevy_math::UVec4;
    use bevy_render::render_resource::ShaderType;

    use super::*;

    /// The retained buffers must bind exactly the byte size upstream's
    /// `StorageBuffer` serializes for the same element counts.
    #[test]
    fn retained_sizes_match_upstream_serialized_sizes() {
        for n in [0usize, 1, 7, 256, 3456, 4096, 65536] {
            let index_lists = GpuClusterableObjectIndexListsStorage { data: vec![0; n] };
            assert_eq!(
                GpuClusterableObjectIndexListsStorage::calculate_size_for(n as u64),
                index_lists.size(),
                "index lists, n = {n}"
            );
            let offsets = GpuClusterOffsetsAndCountsStorage {
                data: vec![[UVec4::ZERO; 2]; n],
            };
            assert_eq!(
                GpuClusterOffsetsAndCountsStorage::calculate_size_for(n as u64),
                offsets.size(),
                "offsets and counts, n = {n}"
            );
        }
    }
}
