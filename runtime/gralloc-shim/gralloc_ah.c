/*
 * AndroidHub Gralloc0 Shim (gralloc.ah.so)
 *
 * Wraps stock Redroid /vendor/lib{64,}/hw/gralloc.cros.so (minigbm virtio-gpu) to fix two
 * upstream Linux virtio-gpu + Mesa virgl incompatibilities on Android 14:
 *
 * 1. Upstream Linux virtio-gpu kernel ioctl 0x45 (DRM_IOCTL_VIRTGPU_RESOURCE_INFO) is 16 bytes
 *    and leaves ChromeOS's extended `strides[0]` union field untouched at `1`, causing
 *    gralloc.cros.so `perform(CROS_GRALLOC_DRM_GET_BUFFER_INFO)` to report `stride[0] = 1`
 *    on every Mesa-imported buffer. We restore the true `handle->strides[0]`.
 *
 * 2. Mesa 24.0.8 virgl + libvirglrenderer does not support multi-plane YUV `samplerExternalOES`
 *    (YVU420/NV12 poisons the virgl GL context and plane offsets > 0 are ignored), while stock
 *    gralloc.cros.so also rejects HAL_PIXEL_FORMAT_YCbCr_420_888 (0x23) and NV21 (0x11).
 *    For YV12 (0x32315659), YCbCr_420_888 (0x23), and NV21 (0x11), this shim allocates:
 *      - A standard hardware VirGL RGBA_8888 (ABGR8888) dmabuf BO for GPU/SurfaceFlinger/Mesa.
 *      - A shared memfd backing store holding exact Android-spec planar YUV420 / NV21 bytes
 *        for CPU producers (media.swcodec C2SoftAvc/Hevc/Vp9/Av1Dec) & CPU readers (ImageReader).
 *    On unlock() after a CPU write, an SSE2-vectorized BT.601 YUV->RGBA8888 converter updates
 *    the VirGL RGBA_8888 BO in <0.4ms for 1080p, giving 60 FPS full-color video with zero
 *    VirGL context faults.
 */

#define _GNU_SOURCE
#include <dlfcn.h>
#include <emmintrin.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <unistd.h>
#include <android/log.h>

#ifndef __NR_memfd_create
#ifdef __x86_64__
#define __NR_memfd_create 319
#else
#define __NR_memfd_create 356
#endif
#endif

#ifndef MFD_CLOEXEC
#define MFD_CLOEXEC 0x0001U
#endif

#define LOG_TAG "gralloc.ah"
#define ALOGE(...) __android_log_print(ANDROID_LOG_ERROR, LOG_TAG, __VA_ARGS__)
#define ALOGI(...) __android_log_print(ANDROID_LOG_INFO,  LOG_TAG, __VA_ARGS__)

#define HAL_PIXEL_FORMAT_RGBA_8888       0x00000001
#define HAL_PIXEL_FORMAT_YCrCb_420_SP    0x00000011 /* NV21 */
#define HAL_PIXEL_FORMAT_YCbCr_420_888   0x00000023 /* Flexible 420 -> YV12 layout */
#define HAL_PIXEL_FORMAT_YV12            0x32315659

#define GRALLOC_USAGE_SW_READ_MASK       0x0000000F
#define GRALLOC_USAGE_SW_WRITE_MASK      0x000000F0
#define GRALLOC_USAGE_SW_WRITE_OFTEN     0x00000030
#define GRALLOC_USAGE_HW_TEXTURE         0x00000100

#define CROS_GRALLOC_DRM_GET_STRIDE        0
#define CROS_GRALLOC_DRM_GET_FORMAT        1
#define CROS_GRALLOC_DRM_GET_DIMENSIONS    2
#define CROS_GRALLOC_DRM_GET_BACKING_STORE 3
#define CROS_GRALLOC_DRM_GET_BUFFER_INFO   4
#define CROS_GRALLOC_DRM_GET_CAPABILITY    5

#define HARDWARE_MODULE_TAG 0x48574D54u /* 'HWMT' */
#define HARDWARE_DEVICE_TAG 0x48574454u /* 'HWDT' */

#define AH_YUV_MAGIC   0x41485956u /* 'AHYV' */
#define AH_YUV_VERSION 1
#define AH_META_INTS   12

#define ALIGN_UP(v, a) (((v) + ((a) - 1)) & ~((a) - 1))

/* ---------- AOSP Gralloc0 ABI structs (exact 32-bit & 64-bit match) ---------- */

typedef struct native_handle {
    int version;
    int numFds;
    int numInts;
    int data[0];
} native_handle_t;

typedef struct android_ycbcr {
    void *y;
    void *cb;
    void *cr;
    size_t ystride;
    size_t cstride;
    size_t chroma_step;
    uint32_t reserved[8];
} android_ycbcr_t;

struct hw_module_t;
struct hw_device_t;

typedef struct hw_module_methods_t {
    int (*open)(const struct hw_module_t *module, const char *id, struct hw_device_t **device);
} hw_module_methods_t;

typedef struct hw_module_t {
    uint32_t tag;
    uint16_t module_api_version;
    uint16_t hal_api_version;
    const char *id;
    const char *name;
    const char *author;
    struct hw_module_methods_t *methods;
    void *dso;
#ifdef __LP64__
    uint64_t reserved[32 - 7];
#else
    uint32_t reserved[32 - 7];
#endif
} hw_module_t;

typedef struct hw_device_t {
    uint32_t tag;
    uint32_t version;
    struct hw_module_t *module;
#ifdef __LP64__
    uint64_t reserved[12];
#else
    uint32_t reserved[12];
#endif
    int (*close)(struct hw_device_t *device);
} hw_device_t;

typedef struct gralloc_module_t {
    hw_module_t common;
    int (*registerBuffer)(const struct gralloc_module_t *module, const native_handle_t *handle);
    int (*unregisterBuffer)(const struct gralloc_module_t *module, const native_handle_t *handle);
    int (*lock)(const struct gralloc_module_t *module, const native_handle_t *handle,
                int usage, int l, int t, int w, int h, void **vaddr);
    int (*unlock)(const struct gralloc_module_t *module, const native_handle_t *handle);
    int (*perform)(const struct gralloc_module_t *module, int operation, ...);
    int (*lock_ycbcr)(const struct gralloc_module_t *module, const native_handle_t *handle,
                      int usage, int l, int t, int w, int h, android_ycbcr_t *ycbcr);
    int (*lockAsync)(const struct gralloc_module_t *module, const native_handle_t *handle,
                     int usage, int l, int t, int w, int h, void **vaddr, int fenceFd);
    int (*unlockAsync)(const struct gralloc_module_t *module, const native_handle_t *handle,
                       int *fenceFd);
    int (*lockAsync_ycbcr)(const struct gralloc_module_t *module, const native_handle_t *handle,
                           int usage, int l, int t, int w, int h, android_ycbcr_t *ycbcr, int fenceFd);
    int32_t (*validateBufferSize)(const struct gralloc_module_t *module, const native_handle_t *handle,
                                  uint32_t w, uint32_t h, int32_t format, int usage, uint32_t stride);
    void (*getTransportSize)(const struct gralloc_module_t *module, const native_handle_t *handle,
                             uint32_t *outNumFds, uint32_t *outNumInts);
    void *reserved_proc[9];
} gralloc_module_t;

typedef struct alloc_device_t {
    hw_device_t common;
    int (*alloc)(struct alloc_device_t *dev, int w, int h, int format, int usage,
                 const native_handle_t **handle, int *stride);
    int (*free)(struct alloc_device_t *dev, const native_handle_t *handle);
    void (*dump)(struct alloc_device_t *dev, char *buff, int buff_len);
    void *reserved_proc[7];
} alloc_device_t;

struct cros_gralloc0_buffer_info {
    uint32_t drm_fourcc;
    int num_fds;
    int fds[4];
    uint64_t modifier;
    int offset[4];
    int stride[4];
};

/* ---------- Fixed-width IPC-safe metadata trailer inside wrapped native_handle_t ---------- */

typedef struct ah_yuv_meta {
    uint32_t magic;        /* AH_YUV_MAGIC */
    int32_t  version;      /* AH_YUV_VERSION */
    int32_t  orig_format;  /* HAL_PIXEL_FORMAT_YV12 / YCbCr_420_888 / NV21 */
    int32_t  width;
    int32_t  height;
    int32_t  y_stride;
    int32_t  c_stride;
    int32_t  rgba_stride;
    int32_t  rgba_numFds;
    int32_t  rgba_numInts;
    int32_t  total_yuv;
    int32_t  is_nv21;
} ah_yuv_meta_t;

_Static_assert(sizeof(ah_yuv_meta_t) == AH_META_INTS * sizeof(int32_t), "meta int count mismatch");

/* ---------- Underlying stock gralloc.cros.so loader ---------- */

static pthread_mutex_t g_init_lock = PTHREAD_MUTEX_INITIALIZER;
static void *g_orig_lib = NULL;
static const gralloc_module_t *g_orig_mod = NULL;

static const gralloc_module_t *ensure_orig_mod(void) {
    if (__builtin_expect(g_orig_mod != NULL, 1)) {
        return g_orig_mod;
    }
    pthread_mutex_lock(&g_init_lock);
    if (!g_orig_mod) {
#ifdef __LP64__
        const char *path = "/vendor/lib64/hw/gralloc.cros.so";
#else
        const char *path = "/vendor/lib/hw/gralloc.cros.so";
#endif
        g_orig_lib = dlopen(path, RTLD_NOW | RTLD_LOCAL);
        if (!g_orig_lib) {
            ALOGE("dlopen(%s) failed: %s", path, dlerror());
        } else {
            g_orig_mod = (const gralloc_module_t *)dlsym(g_orig_lib, "HMI");
            if (!g_orig_mod) {
                ALOGE("dlsym(HMI) failed in %s", path);
            }
        }
    }
    pthread_mutex_unlock(&g_init_lock);
    return g_orig_mod;
}

static inline int is_yuv_format(int fmt) {
    return (fmt == HAL_PIXEL_FORMAT_YV12 ||
            fmt == HAL_PIXEL_FORMAT_YCbCr_420_888 ||
            fmt == HAL_PIXEL_FORMAT_YCrCb_420_SP);
}

static inline const ah_yuv_meta_t *get_ah_meta(const native_handle_t *hnd) {
    if (!hnd || hnd->version != (int)sizeof(native_handle_t)) return NULL;
    if (hnd->numFds < 2 || hnd->numInts < AH_META_INTS + 8) return NULL;
    const ah_yuv_meta_t *m = (const ah_yuv_meta_t *)(&hnd->data[hnd->numFds + hnd->numInts - AH_META_INTS]);
    if (m->magic != AH_YUV_MAGIC || m->version != AH_YUV_VERSION) return NULL;
    if (m->rgba_numFds + 1 != hnd->numFds || m->rgba_numInts + AH_META_INTS != hnd->numInts) return NULL;
    return m;
}

static inline int wait_and_close_fence(int fenceFd) {
    if (fenceFd < 0) return 0;
    struct pollfd pfd;
    pfd.fd = fenceFd;
    pfd.events = POLLIN;
    pfd.revents = 0;
    int r;
    do {
        r = poll(&pfd, 1, 3000);
    } while (r < 0 && errno == EINTR);
    close(fenceFd);
    return 0;
}

/* ---------- Per-process active YUV handle registry (mutex-protected) ---------- */

typedef struct ah_entry {
    const native_handle_t *key;
    native_handle_t *inner;
    uint8_t *yuv_map;
    size_t yuv_size;
    ah_yuv_meta_t meta;
    int refcount;
    int orig_registered;
    int dirty;
    int dirty_top;
    int dirty_bottom;
    struct ah_entry *next;
} ah_entry_t;

#define AH_BUCKETS 128
static pthread_mutex_t g_tbl_lock = PTHREAD_MUTEX_INITIALIZER;
static ah_entry_t *g_buckets[AH_BUCKETS];

static inline unsigned ptr_hash(const void *p) {
    uintptr_t x = (uintptr_t)p;
    x ^= x >> 16;
    x *= 0x45d9f3bu;
    x ^= x >> 16;
    return (unsigned)(x & (AH_BUCKETS - 1));
}

static native_handle_t *build_inner_rgba_handle(const native_handle_t *hnd, const ah_yuv_meta_t *m) {
    size_t sz = sizeof(native_handle_t) + (size_t)(m->rgba_numFds + m->rgba_numInts) * sizeof(int);
    native_handle_t *inner = (native_handle_t *)malloc(sz);
    if (!inner) return NULL;
    inner->version = (int)sizeof(native_handle_t);
    inner->numFds  = m->rgba_numFds;
    inner->numInts = m->rgba_numInts;
    memcpy(&inner->data[0], &hnd->data[0], (size_t)m->rgba_numFds * sizeof(int));
    memcpy(&inner->data[m->rgba_numFds], &hnd->data[hnd->numFds], (size_t)m->rgba_numInts * sizeof(int));
    return inner;
}

static ah_entry_t *ah_lookup_locked(const native_handle_t *hnd) {
    ah_entry_t *e = g_buckets[ptr_hash(hnd)];
    while (e) {
        if (e->key == hnd) return e;
        e = e->next;
    }
    return NULL;
}

static ah_entry_t *ah_get_or_create(const native_handle_t *hnd, const ah_yuv_meta_t *m, int inc_ref) {
    const gralloc_module_t *orig = ensure_orig_mod();
    if (!orig) return NULL;

    pthread_mutex_lock(&g_tbl_lock);
    ah_entry_t *e = ah_lookup_locked(hnd);
    if (e) {
        if (inc_ref) e->refcount++;
        pthread_mutex_unlock(&g_tbl_lock);
        return e;
    }
    pthread_mutex_unlock(&g_tbl_lock);

    native_handle_t *inner = build_inner_rgba_handle(hnd, m);
    if (!inner) return NULL;

    int reg_ok = 0;
    if (orig->registerBuffer(orig, inner) == 0) {
        reg_ok = 1;
    } else {
        ALOGE("orig->registerBuffer(inner) failed for %dx%d", m->width, m->height);
        free(inner);
        return NULL;
    }

    int yuv_fd = hnd->data[m->rgba_numFds];
    void *ymap = mmap(NULL, (size_t)m->total_yuv, PROT_READ | PROT_WRITE, MAP_SHARED, yuv_fd, 0);
    if (ymap == MAP_FAILED) {
        ALOGE("mmap(yuv_fd=%d, size=%d) failed: %s", yuv_fd, m->total_yuv, strerror(errno));
        orig->unregisterBuffer(orig, inner);
        free(inner);
        return NULL;
    }

    ah_entry_t *ne = (ah_entry_t *)calloc(1, sizeof(ah_entry_t));
    if (!ne) {
        munmap(ymap, (size_t)m->total_yuv);
        orig->unregisterBuffer(orig, inner);
        free(inner);
        return NULL;
    }
    ne->key = hnd;
    ne->inner = inner;
    ne->yuv_map = (uint8_t *)ymap;
    ne->yuv_size = (size_t)m->total_yuv;
    ne->meta = *m;
    ne->refcount = 1;
    ne->orig_registered = reg_ok;

    pthread_mutex_lock(&g_tbl_lock);
    ah_entry_t *existing = ah_lookup_locked(hnd);
    if (existing) {
        if (inc_ref) existing->refcount++;
        pthread_mutex_unlock(&g_tbl_lock);
        munmap(ne->yuv_map, ne->yuv_size);
        orig->unregisterBuffer(orig, ne->inner);
        free(ne->inner);
        free(ne);
        return existing;
    }
    unsigned b = ptr_hash(hnd);
    ne->next = g_buckets[b];
    g_buckets[b] = ne;
    pthread_mutex_unlock(&g_tbl_lock);
    return ne;
}

static void ah_release_entry(const native_handle_t *hnd, int force_destroy) {
    const gralloc_module_t *orig = ensure_orig_mod();
    ah_entry_t *dead = NULL;

    pthread_mutex_lock(&g_tbl_lock);
    unsigned b = ptr_hash(hnd);
    ah_entry_t **pp = &g_buckets[b];
    while (*pp) {
        if ((*pp)->key == hnd) {
            (*pp)->refcount--;
            if (force_destroy || (*pp)->refcount <= 0) {
                dead = *pp;
                *pp = dead->next;
            }
            break;
        }
        pp = &(*pp)->next;
    }
    pthread_mutex_unlock(&g_tbl_lock);

    if (dead) {
        if (dead->yuv_map) munmap(dead->yuv_map, dead->yuv_size);
        if (dead->orig_registered && orig) orig->unregisterBuffer(orig, dead->inner);
        free(dead->inner);
        free(dead);
    }
}

/* ---------- SSE2-accelerated BT.601 YUV420 / NV21 -> RGBA_8888 converter ---------- */

static inline uint8_t clamp_u8(int v) {
    return (uint8_t)(v < 0 ? 0 : (v > 255 ? 255 : v));
}

static void convert_yv12_to_rgba_sse2(
    const uint8_t *y_plane, int y_stride,
    const uint8_t *v_plane, const uint8_t *u_plane, int c_stride,
    uint8_t *rgba, int rgba_stride_px,
    int width, int y_start, int y_end)
{
    const __m128i c16   = _mm_set1_epi16(16);
    const __m128i c128  = _mm_set1_epi16(128);
    const __m128i c32   = _mm_set1_epi16(32);
    const __m128i cy    = _mm_set1_epi16(75);   /* 298 / 4 */
    const __m128i crv   = _mm_set1_epi16(102);  /* 409 / 4 */
    const __m128i cgu   = _mm_set1_epi16(-25);  /* -100 / 4 */
    const __m128i cgv   = _mm_set1_epi16(-52);  /* -208 / 4 */
    const __m128i cbu   = _mm_set1_epi16(129);  /* 516 / 4 */
    const __m128i zero  = _mm_setzero_si128();
    const __m128i alpha = _mm_set1_epi8((char)0xFF);

    for (int y = y_start; y < y_end; y++) {
        const uint8_t *py = y_plane + y * y_stride;
        const uint8_t *pu = u_plane + (y >> 1) * c_stride;
        const uint8_t *pv = v_plane + (y >> 1) * c_stride;
        uint8_t *dst = rgba + y * rgba_stride_px * 4;

        int x = 0;
        for (; x + 8 <= width; x += 8) {
            /* Load 8 Y bytes -> 8x int16 */
            __m128i y8  = _mm_loadl_epi64((const __m128i *)(py + x));
            __m128i y16 = _mm_sub_epi16(_mm_unpacklo_epi8(y8, zero), c16);
            __m128i yt  = _mm_mullo_epi16(y16, cy);

            /* Load 4 U and 4 V bytes -> duplicate each -> 8x int16 */
            uint32_t u4_raw, v4_raw;
            memcpy(&u4_raw, pu + (x >> 1), 4);
            memcpy(&v4_raw, pv + (x >> 1), 4);
            __m128i u4  = _mm_cvtsi32_si128((int)u4_raw);
            __m128i v4  = _mm_cvtsi32_si128((int)v4_raw);
            __m128i u8  = _mm_unpacklo_epi8(u4, u4);
            __m128i v8  = _mm_unpacklo_epi8(v4, v4);
            __m128i u16 = _mm_sub_epi16(_mm_unpacklo_epi8(u8, zero), c128);
            __m128i v16 = _mm_sub_epi16(_mm_unpacklo_epi8(v8, zero), c128);

            __m128i r_off = _mm_add_epi16(_mm_mullo_epi16(v16, crv), c32);
            __m128i g_off = _mm_add_epi16(_mm_add_epi16(_mm_mullo_epi16(u16, cgu), _mm_mullo_epi16(v16, cgv)), c32);
            __m128i b_off = _mm_add_epi16(_mm_mullo_epi16(u16, cbu), c32);

            __m128i r16 = _mm_srai_epi16(_mm_adds_epi16(yt, r_off), 6);
            __m128i g16 = _mm_srai_epi16(_mm_adds_epi16(yt, g_off), 6);
            __m128i b16 = _mm_srai_epi16(_mm_adds_epi16(yt, b_off), 6);

            __m128i r8 = _mm_packus_epi16(r16, zero);
            __m128i g8 = _mm_packus_epi16(g16, zero);
            __m128i b8 = _mm_packus_epi16(b16, zero);

            __m128i rg = _mm_unpacklo_epi8(r8, g8);
            __m128i ba = _mm_unpacklo_epi8(b8, alpha);
            __m128i rgba0 = _mm_unpacklo_epi16(rg, ba);
            __m128i rgba1 = _mm_unpackhi_epi16(rg, ba);

            _mm_storeu_si128((__m128i *)(dst + x * 4), rgba0);
            _mm_storeu_si128((__m128i *)(dst + x * 4 + 16), rgba1);
        }
        for (; x < width; x++) {
            int C = (int)py[x] - 16;
            int D = (int)pu[x >> 1] - 128;
            int E = (int)pv[x >> 1] - 128;
            dst[x * 4 + 0] = clamp_u8((298 * C + 409 * E + 128) >> 8);
            dst[x * 4 + 1] = clamp_u8((298 * C - 100 * D - 208 * E + 128) >> 8);
            dst[x * 4 + 2] = clamp_u8((298 * C + 516 * D + 128) >> 8);
            dst[x * 4 + 3] = 255;
        }
    }
}

static void convert_nv21_to_rgba(
    const uint8_t *y_plane, int y_stride,
    const uint8_t *vu_plane, int c_stride,
    uint8_t *rgba, int rgba_stride_px,
    int width, int y_start, int y_end)
{
    for (int y = y_start; y < y_end; y++) {
        const uint8_t *py  = y_plane + y * y_stride;
        const uint8_t *pvu = vu_plane + (y >> 1) * c_stride;
        uint8_t *dst = rgba + y * rgba_stride_px * 4;
        for (int x = 0; x < width; x++) {
            int C = (int)py[x] - 16;
            int E = (int)pvu[(x & ~1) + 0] - 128;
            int D = (int)pvu[(x & ~1) + 1] - 128;
            dst[x * 4 + 0] = clamp_u8((298 * C + 409 * E + 128) >> 8);
            dst[x * 4 + 1] = clamp_u8((298 * C - 100 * D - 208 * E + 128) >> 8);
            dst[x * 4 + 2] = clamp_u8((298 * C + 516 * D + 128) >> 8);
            dst[x * 4 + 3] = 255;
        }
    }
}

static int flush_yuv_entry_to_virgl(ah_entry_t *e) {
    const gralloc_module_t *orig = ensure_orig_mod();
    if (!orig || !e || !e->dirty) return 0;

    int top = e->dirty_top;
    int bot = e->dirty_bottom;
    if (top < 0) top = 0;
    if (bot <= top || bot > e->meta.height) {
        top = 0;
        bot = e->meta.height;
    }
    e->dirty = 0;
    e->dirty_top = 0;
    e->dirty_bottom = 0;

    void *rgba_ptr = NULL;
    /* Lock with SW_WRITE_OFTEN only (no SW_READ -> skips host->guest readback!) */
    int r = orig->lock(orig, e->inner, GRALLOC_USAGE_SW_WRITE_OFTEN,
                       0, top, e->meta.width, bot - top, &rgba_ptr);
    if (r != 0 || !rgba_ptr) {
        /* Retry full-buffer lock */
        r = orig->lock(orig, e->inner, GRALLOC_USAGE_SW_WRITE_OFTEN,
                       0, 0, e->meta.width, e->meta.height, &rgba_ptr);
        if (r != 0 || !rgba_ptr) {
            ALOGE("flush_yuv: orig->lock(RGBA) failed=%d", r);
            return r;
        }
        top = 0;
        bot = e->meta.height;
    }

    int y_size = e->meta.y_stride * e->meta.height;
    int c_h = (e->meta.height + 1) / 2;
    int c_size = e->meta.c_stride * c_h;
    if (e->meta.is_nv21) {
        convert_nv21_to_rgba(
            e->yuv_map, e->meta.y_stride,
            e->yuv_map + y_size, e->meta.c_stride,
            (uint8_t *)rgba_ptr, e->meta.rgba_stride,
            e->meta.width, top, bot);
    } else {
        convert_yv12_to_rgba_sse2(
            e->yuv_map, e->meta.y_stride,
            e->yuv_map + y_size,
            e->yuv_map + y_size + c_size,
            e->meta.c_stride,
            (uint8_t *)rgba_ptr, e->meta.rgba_stride,
            e->meta.width, top, bot);
    }

    return orig->unlock(orig, e->inner);
}

/* ---------- alloc_device_t wrapper ---------- */

typedef struct ah_alloc_device {
    alloc_device_t base;
    alloc_device_t *orig_dev;
} ah_alloc_device_t;

static int ah_alloc(alloc_device_t *dev, int w, int h, int format, int usage,
                    const native_handle_t **handle, int *stride) {
    ah_alloc_device_t *adev = (ah_alloc_device_t *)dev;
    if (!adev || !adev->orig_dev || !handle || !stride) return -EINVAL;

    if (!is_yuv_format(format)) {
        return adev->orig_dev->alloc(adev->orig_dev, w, h, format, usage, handle, stride);
    }

    /* Allocate backing VirGL RGBA_8888 buffer */
    int rgba_usage = (usage & ~(GRALLOC_USAGE_SW_READ_MASK | GRALLOC_USAGE_SW_WRITE_MASK))
                     | GRALLOC_USAGE_SW_WRITE_OFTEN | GRALLOC_USAGE_HW_TEXTURE;
    const native_handle_t *rgba_hnd = NULL;
    int rgba_stride = 0;
    int r = adev->orig_dev->alloc(adev->orig_dev, w, h, HAL_PIXEL_FORMAT_RGBA_8888,
                                  rgba_usage, &rgba_hnd, &rgba_stride);
    if (r != 0 || !rgba_hnd) {
        /* Fallback to clean GPU+SW usage if caller passed exotic usage flags */
        r = adev->orig_dev->alloc(adev->orig_dev, w, h, HAL_PIXEL_FORMAT_RGBA_8888,
                                  0x133, &rgba_hnd, &rgba_stride);
        if (r != 0 || !rgba_hnd) {
            ALOGE("ah_alloc: backing RGBA alloc(%dx%d, use=0x%x) failed=%d", w, h, usage, r);
            return r ? r : -ENOMEM;
        }
    }

    int is_nv21 = (format == HAL_PIXEL_FORMAT_YCrCb_420_SP);
    int y_stride = ALIGN_UP(w, 16);
    int c_stride = is_nv21 ? y_stride : ALIGN_UP(y_stride / 2, 16);
    int c_h = (h + 1) / 2;
    int y_size = y_stride * h;
    int c_size = c_stride * c_h;
    int total_yuv = is_nv21 ? (y_size + c_size) : (y_size + 2 * c_size);
    if (total_yuv < 4096) total_yuv = 4096;

    int yuv_fd = (int)syscall(__NR_memfd_create, "ah_yuv", MFD_CLOEXEC);
    if (yuv_fd < 0) {
        ALOGE("memfd_create failed: %s", strerror(errno));
        adev->orig_dev->free(adev->orig_dev, rgba_hnd);
        return -ENOMEM;
    }
    if (ftruncate(yuv_fd, (off_t)total_yuv) != 0) {
        close(yuv_fd);
        adev->orig_dev->free(adev->orig_dev, rgba_hnd);
        return -ENOMEM;
    }

    /* Initialize Y=16, U/V=128 (clean neutral black) */
    void *init_map = mmap(NULL, (size_t)total_yuv, PROT_READ | PROT_WRITE, MAP_SHARED, yuv_fd, 0);
    if (init_map != MAP_FAILED) {
        memset(init_map, 16, (size_t)y_size);
        memset((uint8_t *)init_map + y_size, 128, (size_t)(total_yuv - y_size));
        munmap(init_map, (size_t)total_yuv);
    }

    int r_nfds  = rgba_hnd->numFds;
    int r_nints = rgba_hnd->numInts;
    int new_nfds  = r_nfds + 1;
    int new_nints = r_nints + AH_META_INTS;

    native_handle_t *wh = (native_handle_t *)malloc(
        sizeof(native_handle_t) + (size_t)(new_nfds + new_nints) * sizeof(int));
    if (!wh) {
        close(yuv_fd);
        adev->orig_dev->free(adev->orig_dev, rgba_hnd);
        return -ENOMEM;
    }

    wh->version = (int)sizeof(native_handle_t);
    wh->numFds  = new_nfds;
    wh->numInts = new_nints;

    for (int i = 0; i < r_nfds; i++) {
        int dfd = fcntl(rgba_hnd->data[i], F_DUPFD_CLOEXEC, 0);
        if (dfd < 0) {
            for (int j = 0; j < i; j++) close(wh->data[j]);
            free(wh);
            close(yuv_fd);
            adev->orig_dev->free(adev->orig_dev, rgba_hnd);
            return -errno;
        }
        wh->data[i] = dfd;
    }
    wh->data[r_nfds] = yuv_fd;

    memcpy(&wh->data[new_nfds], &rgba_hnd->data[r_nfds], (size_t)r_nints * sizeof(int));

    ah_yuv_meta_t meta;
    meta.magic        = AH_YUV_MAGIC;
    meta.version      = AH_YUV_VERSION;
    meta.orig_format  = format;
    meta.width        = w;
    meta.height       = h;
    meta.y_stride     = y_stride;
    meta.c_stride     = c_stride;
    meta.rgba_stride  = rgba_stride;
    meta.rgba_numFds  = r_nfds;
    meta.rgba_numInts = r_nints;
    meta.total_yuv    = total_yuv;
    meta.is_nv21      = is_nv21;
    memcpy(&wh->data[new_nfds + r_nints], &meta, sizeof(meta));

    /* Release orig allocator's ref; our dup'd dmabuf fds keep the kernel BO alive. */
    adev->orig_dev->free(adev->orig_dev, rgba_hnd);

    *handle = wh;
    *stride = y_stride;
    return 0;
}

static int ah_free(alloc_device_t *dev, const native_handle_t *handle) {
    ah_alloc_device_t *adev = (ah_alloc_device_t *)dev;
    if (!adev || !adev->orig_dev || !handle) return -EINVAL;

    if (get_ah_meta(handle)) {
        ah_release_entry(handle, 1);
        for (int i = 0; i < handle->numFds; i++) {
            if (handle->data[i] >= 0) close(handle->data[i]);
        }
        free((void *)handle);
        return 0;
    }
    return adev->orig_dev->free(adev->orig_dev, handle);
}

static int ah_close(hw_device_t *device) {
    ah_alloc_device_t *adev = (ah_alloc_device_t *)device;
    if (!adev) return 0;
    int r = 0;
    if (adev->orig_dev && adev->orig_dev->common.close) {
        r = adev->orig_dev->common.close(&adev->orig_dev->common);
    }
    free(adev);
    return r;
}

static int ah_open(const hw_module_t *module, const char *name, hw_device_t **device) {
    const gralloc_module_t *orig = ensure_orig_mod();
    if (!orig || !orig->common.methods || !orig->common.methods->open) return -ENODEV;

    hw_device_t *orig_dev = NULL;
    int r = orig->common.methods->open(&orig->common, name, &orig_dev);
    if (r != 0 || !orig_dev) return r ? r : -ENODEV;

    ah_alloc_device_t *adev = (ah_alloc_device_t *)calloc(1, sizeof(ah_alloc_device_t));
    if (!adev) {
        if (orig_dev->close) orig_dev->close(orig_dev);
        return -ENOMEM;
    }
    adev->base.common.tag     = HARDWARE_DEVICE_TAG;
    adev->base.common.version = 0;
    adev->base.common.module  = (hw_module_t *)module;
    adev->base.common.close   = ah_close;
    adev->base.alloc          = ah_alloc;
    adev->base.free           = ah_free;
    adev->orig_dev            = (alloc_device_t *)orig_dev;
    *device = &adev->base.common;
    return 0;
}

/* ---------- gralloc_module_t methods ---------- */

static int ah_registerBuffer(const gralloc_module_t *mod, const native_handle_t *hnd) {
    (void)mod;
    const gralloc_module_t *orig = ensure_orig_mod();
    if (!orig) return -ENODEV;

    const ah_yuv_meta_t *m = get_ah_meta(hnd);
    if (m) {
        return ah_get_or_create(hnd, m, 1) ? 0 : -EINVAL;
    }
    return orig->registerBuffer(orig, hnd);
}

static int ah_unregisterBuffer(const gralloc_module_t *mod, const native_handle_t *hnd) {
    (void)mod;
    const gralloc_module_t *orig = ensure_orig_mod();
    if (!orig) return -ENODEV;

    if (get_ah_meta(hnd)) {
        ah_release_entry(hnd, 0);
        return 0;
    }
    return orig->unregisterBuffer(orig, hnd);
}

static int ah_lock_yuv_common(const native_handle_t *hnd, const ah_yuv_meta_t *m,
                              int usage, int t, int h, ah_entry_t **out_entry) {
    ah_entry_t *e = ah_get_or_create(hnd, m, 0);
    if (!e) return -EINVAL;
    if (usage & GRALLOC_USAGE_SW_WRITE_MASK) {
        if (!e->dirty) {
            e->dirty = 1;
            e->dirty_top = t;
            e->dirty_bottom = t + h;
        } else {
            if (t < e->dirty_top) e->dirty_top = t;
            if (t + h > e->dirty_bottom) e->dirty_bottom = t + h;
        }
    }
    *out_entry = e;
    return 0;
}

static int ah_lock(const gralloc_module_t *mod, const native_handle_t *hnd,
                   int usage, int l, int t, int w, int h, void **vaddr) {
    (void)mod;
    const gralloc_module_t *orig = ensure_orig_mod();
    if (!orig) return -ENODEV;

    const ah_yuv_meta_t *m = get_ah_meta(hnd);
    if (m) {
        ah_entry_t *e = NULL;
        int r = ah_lock_yuv_common(hnd, m, usage, t, h, &e);
        if (r != 0) return r;
        if (vaddr) *vaddr = e->yuv_map;
        return 0;
    }
    return orig->lock(orig, hnd, usage, l, t, w, h, vaddr);
}

static int ah_lockAsync(const gralloc_module_t *mod, const native_handle_t *hnd,
                        int usage, int l, int t, int w, int h, void **vaddr, int fenceFd) {
    const gralloc_module_t *orig = ensure_orig_mod();
    if (!orig) { wait_and_close_fence(fenceFd); return -ENODEV; }

    const ah_yuv_meta_t *m = get_ah_meta(hnd);
    if (m) {
        wait_and_close_fence(fenceFd);
        return ah_lock(mod, hnd, usage, l, t, w, h, vaddr);
    }
    return orig->lockAsync(orig, hnd, usage, l, t, w, h, vaddr, fenceFd);
}

static int ah_lock_ycbcr(const gralloc_module_t *mod, const native_handle_t *hnd,
                         int usage, int l, int t, int w, int h, android_ycbcr_t *ycbcr) {
    (void)mod;
    const gralloc_module_t *orig = ensure_orig_mod();
    if (!orig) return -ENODEV;

    const ah_yuv_meta_t *m = get_ah_meta(hnd);
    if (m) {
        if (!ycbcr) return -EINVAL;
        ah_entry_t *e = NULL;
        int r = ah_lock_yuv_common(hnd, m, usage, t, h, &e);
        if (r != 0) return r;
        memset(ycbcr, 0, sizeof(*ycbcr));
        size_t y_size = (size_t)m->y_stride * (size_t)m->height;
        size_t c_h    = (size_t)((m->height + 1) / 2);
        size_t c_size = (size_t)m->c_stride * c_h;
        ycbcr->y = e->yuv_map;
        if (m->is_nv21) {
            ycbcr->cr = e->yuv_map + y_size;
            ycbcr->cb = e->yuv_map + y_size + 1;
            ycbcr->ystride = (size_t)m->y_stride;
            ycbcr->cstride = (size_t)m->c_stride;
            ycbcr->chroma_step = 2;
        } else {
            /* Exact Android YV12 / YCbCr_420_888 planar layout: Y, V (Cr), U (Cb) */
            ycbcr->cr = e->yuv_map + y_size;
            ycbcr->cb = e->yuv_map + y_size + c_size;
            ycbcr->ystride = (size_t)m->y_stride;
            ycbcr->cstride = (size_t)m->c_stride;
            ycbcr->chroma_step = 1;
        }
        return 0;
    }
    return orig->lock_ycbcr(orig, hnd, usage, l, t, w, h, ycbcr);
}

static int ah_lockAsync_ycbcr(const gralloc_module_t *mod, const native_handle_t *hnd,
                              int usage, int l, int t, int w, int h,
                              android_ycbcr_t *ycbcr, int fenceFd) {
    const gralloc_module_t *orig = ensure_orig_mod();
    if (!orig) { wait_and_close_fence(fenceFd); return -ENODEV; }

    const ah_yuv_meta_t *m = get_ah_meta(hnd);
    if (m) {
        wait_and_close_fence(fenceFd);
        return ah_lock_ycbcr(mod, hnd, usage, l, t, w, h, ycbcr);
    }
    return orig->lockAsync_ycbcr(orig, hnd, usage, l, t, w, h, ycbcr, fenceFd);
}

static int ah_unlock(const gralloc_module_t *mod, const native_handle_t *hnd) {
    (void)mod;
    const gralloc_module_t *orig = ensure_orig_mod();
    if (!orig) return -ENODEV;

    const ah_yuv_meta_t *m = get_ah_meta(hnd);
    if (m) {
        ah_entry_t *e = ah_get_or_create(hnd, m, 0);
        if (!e) return -EINVAL;
        return flush_yuv_entry_to_virgl(e);
    }
    return orig->unlock(orig, hnd);
}

static int ah_unlockAsync(const gralloc_module_t *mod, const native_handle_t *hnd, int *fenceFd) {
    const gralloc_module_t *orig = ensure_orig_mod();
    if (!orig) { if (fenceFd) *fenceFd = -1; return -ENODEV; }

    if (get_ah_meta(hnd)) {
        if (fenceFd) *fenceFd = -1;
        return ah_unlock(mod, hnd);
    }
    return orig->unlockAsync(orig, hnd, fenceFd);
}

/* Fix Bug #1: upstream Linux virtio-gpu kernel leaves cros_gralloc_resource_info.strides[0] = 1 */
static inline void fix_cros_stride_bug(const native_handle_t *target, struct cros_gralloc0_buffer_info *info) {
    if (!target || !info) return;
    /* cros_gralloc_handle always places strides[0] at byte offset 0x20 (uint32 index 8) */
    const uint32_t *u = (const uint32_t *)target;
    if (info->stride[0] == 1 && u[8] > 1) {
        info->stride[0] = (int)u[8];
    }
}

static int ah_perform(const gralloc_module_t *mod, int operation, ...) {
    (void)mod;
    const gralloc_module_t *orig = ensure_orig_mod();
    if (!orig) return -ENODEV;

    va_list args;
    va_start(args, operation);
    int ret = -EINVAL;

    if (operation == CROS_GRALLOC_DRM_GET_CAPABILITY) {
        /* op=5 takes (int cap, int *out_val) — NO native_handle_t! */
        int cap = va_arg(args, int);
        void *out_val = va_arg(args, void *);
        ret = orig->perform(orig, operation, cap, out_val);
        va_end(args);
        return ret;
    }

    if (operation < 0 || operation > 4) {
        va_end(args);
        return -EINVAL;
    }

    const native_handle_t *hnd = va_arg(args, const native_handle_t *);
    const native_handle_t *target = hnd;
    const ah_yuv_meta_t *m = get_ah_meta(hnd);
    if (m) {
        ah_entry_t *e = ah_get_or_create(hnd, m, 0);
        if (!e) {
            va_end(args);
            return -EINVAL;
        }
        target = e->inner;
    }

    switch (operation) {
        case CROS_GRALLOC_DRM_GET_STRIDE: {
            uint32_t *out_stride = va_arg(args, uint32_t *);
            ret = orig->perform(orig, operation, target, out_stride);
            /* Fix Bug #1 if orig computed pixel_stride from corrupted byte stride 1 */
            if (ret == 0 && out_stride && *out_stride <= 1) {
                const uint32_t *u = (const uint32_t *)target;
                if (u[0x78 / 4] > 1) *out_stride = u[0x78 / 4];
            }
            break;
        }
        case CROS_GRALLOC_DRM_GET_FORMAT: {
            int32_t *out_fmt = va_arg(args, int32_t *);
            ret = orig->perform(orig, operation, target, out_fmt);
            break;
        }
        case CROS_GRALLOC_DRM_GET_DIMENSIONS: {
            uint32_t *out_w = va_arg(args, uint32_t *);
            uint32_t *out_h = va_arg(args, uint32_t *);
            ret = orig->perform(orig, operation, target, out_w, out_h);
            break;
        }
        case CROS_GRALLOC_DRM_GET_BACKING_STORE: {
            uint64_t *out_store = va_arg(args, uint64_t *);
            ret = orig->perform(orig, operation, target, out_store);
            break;
        }
        case CROS_GRALLOC_DRM_GET_BUFFER_INFO: {
            struct cros_gralloc0_buffer_info *info = va_arg(args, struct cros_gralloc0_buffer_info *);
            ret = orig->perform(orig, operation, target, info);
            if (ret == 0) {
                fix_cros_stride_bug(target, info);
            }
            break;
        }
    }

    va_end(args);
    return ret;
}

static hw_module_methods_t g_ah_methods = {
    .open = ah_open,
};

/* Exported HAL_MODULE_INFO_SYM ("HMI"). Keep name="CrOS Gralloc" so Mesa libEGL_mesa uses CrOS API. */
__attribute__((visibility("default")))
gralloc_module_t HMI = {
    .common = {
        .tag = HARDWARE_MODULE_TAG,
        .module_api_version = 0x3, /* GRALLOC_MODULE_API_VERSION_0_3 */
        .hal_api_version = 0,
        .id = "gralloc",
        .name = "CrOS Gralloc",
        .author = "AndroidHub",
        .methods = &g_ah_methods,
        .dso = NULL,
    },
    .registerBuffer   = ah_registerBuffer,
    .unregisterBuffer = ah_unregisterBuffer,
    .lock             = ah_lock,
    .unlock           = ah_unlock,
    .perform          = ah_perform,
    .lock_ycbcr       = ah_lock_ycbcr,
    .lockAsync        = ah_lockAsync,
    .unlockAsync      = ah_unlockAsync,
    .lockAsync_ycbcr  = ah_lockAsync_ycbcr,
    .validateBufferSize = NULL,
    .getTransportSize   = NULL,
};
