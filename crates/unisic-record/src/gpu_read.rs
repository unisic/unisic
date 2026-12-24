//! Reads a compositor's dmabuf through the GPU that drew it. Mapping one only works for a
//! linear buffer, and NVIDIA cannot draw into those, so niri has nothing to offer there. EGL
//! and GLES are loaded at run time: without them the stream asks for a linear buffer to map.

use libloading::Library;
use std::{
    ffi::{CStr, c_char, c_int, c_uint, c_void},
    os::fd::RawFd,
};

type Ptr = *mut c_void;

/// "The layout the driver picks by itself", for drivers that know no modifiers.
pub const MOD_INVALID: u64 = 0x00ff_ffff_ffff_ffff;
/// drm_fourcc.h: XR24 and AR24, SPA's BGRx and BGRA.
const XRGB8888: c_int = 0x3432_5258;
const ARGB8888: c_int = 0x3432_5241;

const EGL_NONE: c_int = 0x3038;
const EGL_OPENGL_ES_API: c_uint = 0x30A0;
const EGL_CONTEXT_CLIENT_VERSION: c_int = 0x3098;
const EGL_PLATFORM_WAYLAND: c_uint = 0x31D8;
const EGL_LINUX_DMA_BUF: c_uint = 0x3270;
const GL_TEXTURE_2D: c_uint = 0x0DE1;
const GL_FRAMEBUFFER: c_uint = 0x8D40;
const GL_COLOR_ATTACHMENT0: c_uint = 0x8CE0;
const GL_FRAMEBUFFER_COMPLETE: c_uint = 0x8CD5;
const GL_EXTENSIONS: c_uint = 0x1F03;
const GL_BGRA: c_uint = 0x80E1;
const GL_UNSIGNED_BYTE: c_uint = 0x1401;

/// Declares the C functions and loads each one with `$load(name)`.
macro_rules! functions {
    ($name:ident { $($field:ident = $symbol:literal: fn($($arg:ty),*) $(-> $ret:ty)?;)* }) => {
        struct $name { $($field: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)* }
        impl $name {
            /// SAFETY: every address `load` returns is the C function of that name.
            unsafe fn load(load: impl Fn(&CStr) -> Option<Ptr>) -> Option<Self> {
                Some(Self { $($field: unsafe { std::mem::transmute::<Ptr, unsafe extern "C" fn($($arg),*) $(-> $ret)?>(load($symbol)?) },)* })
            }
        }
    };
}

functions!(Egl {
    get_platform_display = c"eglGetPlatformDisplay": fn(c_uint, Ptr, *const isize) -> Ptr;
    initialize = c"eglInitialize": fn(Ptr, *mut c_int, *mut c_int) -> c_uint;
    terminate = c"eglTerminate": fn(Ptr) -> c_uint;
    bind_api = c"eglBindAPI": fn(c_uint) -> c_uint;
    create_context = c"eglCreateContext": fn(Ptr, Ptr, Ptr, *const c_int) -> Ptr;
    destroy_context = c"eglDestroyContext": fn(Ptr, Ptr) -> c_uint;
    make_current = c"eglMakeCurrent": fn(Ptr, Ptr, Ptr, Ptr) -> c_uint;
    query_modifiers = c"eglQueryDmaBufModifiersEXT": fn(Ptr, c_int, c_int, *mut u64, *mut c_uint, *mut c_int) -> c_uint;
    create_image = c"eglCreateImageKHR": fn(Ptr, Ptr, c_uint, Ptr, *const c_int) -> Ptr;
    destroy_image = c"eglDestroyImageKHR": fn(Ptr, Ptr) -> c_uint;
});

functions!(Gl {
    get_string = c"glGetString": fn(c_uint) -> *const c_char;
    get_error = c"glGetError": fn() -> c_uint;
    gen_textures = c"glGenTextures": fn(c_int, *mut c_uint);
    bind_texture = c"glBindTexture": fn(c_uint, c_uint);
    delete_textures = c"glDeleteTextures": fn(c_int, *const c_uint);
    gen_framebuffers = c"glGenFramebuffers": fn(c_int, *mut c_uint);
    bind_framebuffer = c"glBindFramebuffer": fn(c_uint, c_uint);
    framebuffer_texture = c"glFramebufferTexture2D": fn(c_uint, c_uint, c_uint, c_uint, c_int);
    framebuffer_status = c"glCheckFramebufferStatus": fn(c_uint) -> c_uint;
    read_pixels = c"glReadPixels": fn(c_int, c_int, c_int, c_int, c_uint, c_uint, Ptr);
    image_target = c"glEGLImageTargetTexture2DOES": fn(c_uint, Ptr);
});

/// One plane of a buffer; layouts with compression data have more than one.
#[derive(Clone, Copy)]
pub struct Plane {
    pub fd: RawFd,
    pub offset: u32,
    pub stride: u32,
}

/// A GL context without a window, current on the thread that made it and used only there.
pub struct GpuReader {
    egl: Egl,
    gl: Gl,
    display: Ptr,
    context: Ptr,
    framebuffer: c_uint,
    _lib: Library,
}

impl GpuReader {
    /// On the compositor's own GPU: the Wayland platform picks the one that made the buffers.
    pub fn new() -> Option<Self> {
        // SAFETY: the signatures are the ones of the EGL and GLES headers; every result is checked.
        unsafe {
            let lib = Library::new("libEGL.so.1").ok()?;
            let address: unsafe extern "C" fn(*const c_char) -> Ptr = *lib.get(b"eglGetProcAddress\0").ok()?;
            let load = |name: &CStr| {
                let exported = lib.get::<Ptr>(name.to_bytes_with_nul()).ok().map(|s| *s);
                exported.or_else(|| Some(address(name.as_ptr()))).filter(|p| !p.is_null())
            };
            let egl = Egl::load(load)?;
            // No display given: EGL opens a Wayland connection of its own and closes it in terminate.
            let display = (egl.get_platform_display)(EGL_PLATFORM_WAYLAND, std::ptr::null_mut(), std::ptr::null());
            if display.is_null() || (egl.initialize)(display, std::ptr::null_mut(), std::ptr::null_mut()) == 0 {
                return None;
            }
            let gl = Gl::load(load);
            (egl.bind_api)(EGL_OPENGL_ES_API);
            let none = std::ptr::null_mut();
            let context = (egl.create_context)(display, none, none, [EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE].as_ptr());
            let (Some(gl), false) = (gl, context.is_null()) else {
                if !context.is_null() {
                    (egl.destroy_context)(display, context);
                }
                (egl.terminate)(display);
                return None;
            };
            let mut reader = Self { egl, gl, display, context, framebuffer: 0, _lib: lib };
            if (reader.egl.make_current)(display, none, none, context) == 0 {
                return None;
            }
            (reader.gl.gen_framebuffers)(1, &mut reader.framebuffer);
            let extensions = (reader.gl.get_string)(GL_EXTENSIONS);
            let bgra = !extensions.is_null() && CStr::from_ptr(extensions).to_bytes().split(|b| *b == b' ').any(|e| e == b"GL_EXT_read_format_bgra");
            bgra.then_some(reader)
        }
    }

    /// The layouts a framebuffer can be made of, which is what reading back needs.
    pub fn modifiers(&self) -> Vec<u64> {
        let (mut all, mut external, mut count) = ([0u64; 128], [0 as c_uint; 128], 0);
        // SAFETY: both arrays hold the 128 entries named.
        let ok = unsafe { (self.egl.query_modifiers)(self.display, XRGB8888, 128, all.as_mut_ptr(), external.as_mut_ptr(), &mut count) };
        let count = if ok == 0 { 0 } else { count.clamp(0, 128) as usize };
        let mut found: Vec<u64> = (0..count).filter(|i| external[*i] == 0 && all[*i] != MOD_INVALID).map(|i| all[i]).collect();
        found.push(MOD_INVALID);
        found
    }

    /// The buffer's picture as tightly packed BGRx/BGRA rows. False when the driver refuses it.
    pub fn read(&self, planes: &[Plane], width: u32, height: u32, modifier: u64, alpha: bool, out: &mut Vec<u8>) -> bool {
        // EGL_DMA_BUF_PLANE{0..3}_{FD,OFFSET,PITCH} and _MODIFIER_{LO,HI}.
        const PLANE: [[c_int; 5]; 4] =
            [[0x3272, 0x3273, 0x3274, 0x3443, 0x3444], [0x3275, 0x3276, 0x3277, 0x3445, 0x3446], [0x3278, 0x3279, 0x327A, 0x3447, 0x3448], [0x3440, 0x3441, 0x3442, 0x3449, 0x344A]];
        let (w, h) = (width as c_int, height as c_int);
        if planes.is_empty() || planes.len() > 4 || !(1..=16384).contains(&w) || !(1..=16384).contains(&h) {
            return false;
        }
        // EGL_WIDTH, EGL_HEIGHT, EGL_LINUX_DRM_FOURCC_EXT.
        let mut attributes = vec![0x3057, w, 0x3056, h, 0x3271, if alpha { ARGB8888 } else { XRGB8888 }];
        for (plane, names) in planes.iter().zip(PLANE) {
            attributes.extend([names[0], plane.fd, names[1], plane.offset as c_int, names[2], plane.stride as c_int]);
            if modifier != MOD_INVALID {
                attributes.extend([names[3], modifier as u32 as c_int, names[4], (modifier >> 32) as c_int]);
            }
        }
        attributes.push(EGL_NONE);
        // SAFETY: the context is current on this thread, `attributes` ends in EGL_NONE and `out` holds h rows of w pixels.
        unsafe {
            let image = (self.egl.create_image)(self.display, std::ptr::null_mut(), EGL_LINUX_DMA_BUF, std::ptr::null_mut(), attributes.as_ptr());
            if image.is_null() {
                return false;
            }
            let texture = self.attach(|| (self.gl.image_target)(GL_TEXTURE_2D, image));
            let complete = (self.gl.framebuffer_status)(GL_FRAMEBUFFER) == GL_FRAMEBUFFER_COMPLETE;
            if complete {
                out.resize(width as usize * height as usize * 4, 0);
                (self.gl.read_pixels)(0, 0, w, h, GL_BGRA, GL_UNSIGNED_BYTE, out.as_mut_ptr().cast());
            }
            let read = (self.gl.get_error)() == 0 && complete;
            (self.gl.delete_textures)(1, &texture);
            (self.egl.destroy_image)(self.display, image);
            read
        }
    }

    /// A new texture, given its picture by `fill`, as the target of the one framebuffer.
    /// SAFETY: the context is current on this thread.
    unsafe fn attach(&self, fill: impl FnOnce()) -> c_uint {
        let mut texture = 0;
        unsafe {
            (self.gl.gen_textures)(1, &mut texture);
            (self.gl.bind_texture)(GL_TEXTURE_2D, texture);
            fill();
            (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, self.framebuffer);
            (self.gl.framebuffer_texture)(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, texture, 0);
        }
        texture
    }
}

impl Drop for GpuReader {
    fn drop(&mut self) {
        let none = std::ptr::null_mut();
        // SAFETY: the display and the context are the ones `new` made; the library closes after this.
        unsafe {
            (self.egl.make_current)(self.display, none, none, none);
            (self.egl.destroy_context)(self.display, self.context);
            (self.egl.terminate)(self.display);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    /// A picture uploaded into a texture and exported as a dmabuf, in the layout the GPU likes,
    /// comes back pixel for pixel. Skipped without a Wayland session on a GPU that exports.
    #[test]
    fn a_buffer_the_gpu_made_reads_back() {
        let Some(gpu) = std::env::var_os("WAYLAND_DISPLAY").and_then(|_| GpuReader::new()) else { return eprintln!("skipped: no EGL on Wayland") };
        const W: usize = 300;
        const H: usize = 70;
        let picture: Vec<u8> = (0..W * H).flat_map(|i| [(i % W) as u8, (i / W) as u8, (i % 7) as u8, 255]).collect();
        // SAFETY: the signatures are the ones of the EGL and GLES headers, on the context of this thread.
        unsafe {
            let address: unsafe extern "C" fn(*const c_char) -> Ptr = *gpu._lib.get(b"eglGetProcAddress\0").unwrap();
            let upload: unsafe extern "C" fn(c_uint, c_int, c_int, c_int, c_int, c_int, c_uint, c_uint, *const u8) = std::mem::transmute(address(c"glTexImage2D".as_ptr()));
            let query: unsafe extern "C" fn(Ptr, Ptr, *mut c_int, *mut c_int, *mut u64) -> c_uint = std::mem::transmute(address(c"eglExportDMABUFImageQueryMESA".as_ptr()));
            let export: unsafe extern "C" fn(Ptr, Ptr, *mut c_int, *mut c_int, *mut c_int) -> c_uint = std::mem::transmute(address(c"eglExportDMABUFImageMESA".as_ptr()));
            const RGBA: c_uint = 0x1908;
            let texture = gpu.attach(|| upload(GL_TEXTURE_2D, 0, RGBA as c_int, W as c_int, H as c_int, 0, RGBA, GL_UNSIGNED_BYTE, picture.as_ptr()));
            // EGL_GL_TEXTURE_2D
            let image = (gpu.egl.create_image)(gpu.display, gpu.context, 0x30B1, texture as usize as Ptr, [EGL_NONE].as_ptr());
            let (mut fourcc, mut count, mut modifier) = (0, 0, 0);
            if image.is_null() || query(gpu.display, image, &mut fourcc, &mut count, &mut modifier) == 0 || count > 4 {
                return eprintln!("skipped: the driver exports no dmabuf");
            }
            let (mut fds, mut strides, mut offsets) = ([-1; 4], [0; 4], [0; 4]);
            assert_ne!(export(gpu.display, image, fds.as_mut_ptr(), strides.as_mut_ptr(), offsets.as_mut_ptr()), 0);
            let owned: Vec<OwnedFd> = fds.iter().filter(|fd| **fd >= 0).map(|fd| OwnedFd::from_raw_fd(*fd)).collect();
            let planes: Vec<Plane> = (0..count as usize).map(|i| Plane { fd: owned[i.min(owned.len() - 1)].as_raw_fd(), offset: offsets[i] as u32, stride: strides[i] as u32 }).collect();
            let mut read = Vec::new();
            eprintln!("layout {modifier:#x}, {count} plane(s), offered {:x?}", gpu.modifiers());
            assert!(gpu.read(&planes, W as u32, H as u32, modifier, true, &mut read));
            // The bytes are RGBA in memory; the reader names the first one blue and hands it back first.
            assert_eq!(read, picture);
            assert!(!gpu.read(&[Plane { fd: -1, offset: 0, stride: 1200 }], W as u32, H as u32, 0, true, &mut read), "a bad descriptor is refused");
        }
    }
}
