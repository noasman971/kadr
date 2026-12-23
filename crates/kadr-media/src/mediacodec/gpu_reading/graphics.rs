//! The few EGL and OpenGL ES 3 calls the GPU reading needs, behind safe functions.
//!
//! Every Android version Kadr runs on has both libraries. All `unsafe` of the GPU
//! reading is here: calls into C, with numbers checked by the driver and memory that
//! Rust owns for the length of the call. A context belongs to the thread that made
//! it (it is not `Send`), and is only current during [`GraphicsContext::with`], so
//! that another user of OpenGL on that thread finds its own.
#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr::{null, null_mut};

use ndk::hardware_buffer::HardwareBuffer;

type EglHandle = *mut c_void;

const EGL_NONE: c_int = 0x3038;
const EGL_SURFACE_TYPE: c_int = 0x3033;
const EGL_PBUFFER_BIT: c_int = 0x0001;
const EGL_RENDERABLE_TYPE: c_int = 0x3040;
const EGL_OPENGL_ES3_BIT: c_int = 0x0040;
const EGL_CONTEXT_CLIENT_VERSION: c_int = 0x3098;
const EGL_WIDTH: c_int = 0x3057;
const EGL_HEIGHT: c_int = 0x3056;
const EGL_NATIVE_BUFFER_ANDROID: u32 = 0x3140;

const GL_NO_ERROR: u32 = 0;
const GL_TRIANGLES: u32 = 4;
const GL_TEXTURE_2D: u32 = 0x0DE1;
const GL_TEXTURE_EXTERNAL_OES: u32 = 0x8D65;
const GL_TEXTURE0: u32 = 0x84C0;
const GL_TEXTURE_MIN_FILTER: u32 = 0x2801;
const GL_TEXTURE_MAG_FILTER: u32 = 0x2800;
const GL_TEXTURE_WRAP_S: u32 = 0x2802;
const GL_TEXTURE_WRAP_T: u32 = 0x2803;
const GL_NEAREST: c_int = 0x2600;
const GL_LINEAR: c_int = 0x2601;
const GL_CLAMP_TO_EDGE: c_int = 0x812F;
const GL_RED: u32 = 0x1903;
const GL_RGBA: u32 = 0x1908;
const GL_FLOAT: u32 = 0x1406;
const GL_UNSIGNED_BYTE: u32 = 0x1401;
const GL_R32F: u32 = 0x822E;
const GL_FRAMEBUFFER: u32 = 0x8D40;
const GL_COLOR_ATTACHMENT0: u32 = 0x8CE0;
const GL_FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
const GL_FRAGMENT_SHADER: u32 = 0x8B30;
const GL_VERTEX_SHADER: u32 = 0x8B31;
const GL_COMPILE_STATUS: u32 = 0x8B81;
const GL_LINK_STATUS: u32 = 0x8B82;
const GL_EXTENSIONS: u32 = 0x1F03;
const GL_PACK_ALIGNMENT: u32 = 0x0D05;
const GL_DITHER: u32 = 0x0BD0;

/// What a drawn picture's pixels are made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum PixelKind {
    /// Four numbers of 8 bits.
    FourBytes = 0x8058,
    /// Three numbers of 10 bits, and one of 2.
    TenBits = 0x8059,
}

#[link(name = "EGL")]
unsafe extern "C" {
    fn eglGetDisplay(native_display: *mut c_void) -> EglHandle;
    fn eglInitialize(display: EglHandle, major: *mut c_int, minor: *mut c_int) -> u32;
    fn eglChooseConfig(
        display: EglHandle,
        attributes: *const c_int,
        configs: *mut EglHandle,
        size: c_int,
        count: *mut c_int,
    ) -> u32;
    fn eglCreateContext(
        display: EglHandle,
        config: EglHandle,
        shared: EglHandle,
        attributes: *const c_int,
    ) -> EglHandle;
    fn eglCreatePbufferSurface(
        display: EglHandle,
        config: EglHandle,
        attributes: *const c_int,
    ) -> EglHandle;
    fn eglMakeCurrent(
        display: EglHandle,
        draw: EglHandle,
        read: EglHandle,
        context: EglHandle,
    ) -> u32;
    fn eglDestroyContext(display: EglHandle, context: EglHandle) -> u32;
    fn eglDestroySurface(display: EglHandle, surface: EglHandle) -> u32;
    fn eglGetError() -> c_int;
    fn eglGetProcAddress(name: *const c_char) -> *mut c_void;
}

#[link(name = "GLESv3")]
unsafe extern "C" {
    fn glGetError() -> u32;
    fn glDisable(what: u32);
    fn glGetString(name: u32) -> *const c_char;
    fn glCreateShader(kind: u32) -> u32;
    fn glShaderSource(shader: u32, count: c_int, text: *const *const c_char, length: *const c_int);
    fn glCompileShader(shader: u32);
    fn glGetShaderiv(shader: u32, name: u32, value: *mut c_int);
    fn glGetShaderInfoLog(shader: u32, size: c_int, length: *mut c_int, text: *mut c_char);
    fn glDeleteShader(shader: u32);
    fn glCreateProgram() -> u32;
    fn glAttachShader(program: u32, shader: u32);
    fn glLinkProgram(program: u32);
    fn glGetProgramiv(program: u32, name: u32, value: *mut c_int);
    fn glGetProgramInfoLog(program: u32, size: c_int, length: *mut c_int, text: *mut c_char);
    fn glUseProgram(program: u32);
    fn glDeleteProgram(program: u32);
    fn glGetUniformLocation(program: u32, name: *const c_char) -> c_int;
    fn glUniform1i(place: c_int, value: c_int);
    fn glUniform2i(place: c_int, first: c_int, second: c_int);
    fn glUniform3i(place: c_int, first: c_int, second: c_int, third: c_int);
    fn glUniform1fv(place: c_int, count: c_int, values: *const f32);
    fn glUniform2fv(place: c_int, count: c_int, values: *const f32);
    fn glUniform3fv(place: c_int, count: c_int, values: *const f32);
    fn glUniform4fv(place: c_int, count: c_int, values: *const f32);
    fn glGenTextures(count: c_int, names: *mut u32);
    fn glDeleteTextures(count: c_int, names: *const u32);
    fn glActiveTexture(unit: u32);
    fn glBindTexture(kind: u32, name: u32);
    fn glTexParameteri(kind: u32, name: u32, value: c_int);
    fn glTexStorage2D(kind: u32, levels: c_int, format: u32, width: c_int, height: c_int);
    fn glTexSubImage2D(
        kind: u32,
        level: c_int,
        x: c_int,
        y: c_int,
        width: c_int,
        height: c_int,
        format: u32,
        number_kind: u32,
        pixels: *const c_void,
    );
    fn glGenFramebuffers(count: c_int, names: *mut u32);
    fn glDeleteFramebuffers(count: c_int, names: *const u32);
    fn glBindFramebuffer(kind: u32, name: u32);
    fn glFramebufferTexture2D(
        kind: u32,
        attachment: u32,
        texture_kind: u32,
        texture: u32,
        level: c_int,
    );
    fn glCheckFramebufferStatus(kind: u32) -> u32;
    fn glViewport(x: c_int, y: c_int, width: c_int, height: c_int);
    fn glDrawArrays(mode: u32, first: c_int, count: c_int);
    fn glPixelStorei(name: u32, value: c_int);
    fn glReadPixels(
        x: c_int,
        y: c_int,
        width: c_int,
        height: c_int,
        format: u32,
        number_kind: u32,
        pixels: *mut c_void,
    );
}

type GetNativeClientBuffer = unsafe extern "C" fn(*const c_void) -> EglHandle;
type CreateImage =
    unsafe extern "C" fn(EglHandle, EglHandle, u32, EglHandle, *const c_int) -> EglHandle;
type DestroyImage = unsafe extern "C" fn(EglHandle, EglHandle) -> u32;
type ImageTargetTexture = unsafe extern "C" fn(u32, EglHandle);

/// The functions of extensions, found by name.
struct ExtensionFunctions {
    get_native_client_buffer: GetNativeClientBuffer,
    create_image: CreateImage,
    destroy_image: DestroyImage,
    image_target_texture: ImageTargetTexture,
}

/// An OpenGL ES 3 context that shows nothing, of the thread that made it.
pub(super) struct GraphicsContext {
    display: EglHandle,
    surface: EglHandle,
    context: EglHandle,
    functions: ExtensionFunctions,
}

impl GraphicsContext {
    /// Makes a context that can read decoders' pictures.
    pub(super) fn new() -> Result<Self, String> {
        // SAFETY: plain calls, with NUL- or `EGL_NONE`-terminated lists and places
        // that outlive them. The display is shared by the whole app and never
        // closed; the context and the surface are closed by `drop`.
        unsafe {
            let display = eglGetDisplay(null_mut());
            if display.is_null() || eglInitialize(display, null_mut(), null_mut()) == 0 {
                return Err(egl_failure("opening the display"));
            }
            let wanted = [
                EGL_SURFACE_TYPE,
                EGL_PBUFFER_BIT,
                EGL_RENDERABLE_TYPE,
                EGL_OPENGL_ES3_BIT,
                EGL_NONE,
            ];
            let (mut config, mut count) = (null_mut(), 0);
            if eglChooseConfig(display, wanted.as_ptr(), &mut config, 1, &mut count) == 0
                || count == 0
            {
                return Err(egl_failure("choosing a configuration"));
            }
            let functions = ExtensionFunctions {
                get_native_client_buffer: std::mem::transmute::<*mut c_void, GetNativeClientBuffer>(
                    extension_function(c"eglGetNativeClientBufferANDROID")?,
                ),
                create_image: std::mem::transmute::<*mut c_void, CreateImage>(extension_function(
                    c"eglCreateImageKHR",
                )?),
                destroy_image: std::mem::transmute::<*mut c_void, DestroyImage>(
                    extension_function(c"eglDestroyImageKHR")?,
                ),
                image_target_texture: std::mem::transmute::<*mut c_void, ImageTargetTexture>(
                    extension_function(c"glEGLImageTargetTexture2DOES")?,
                ),
            };
            let version = [EGL_CONTEXT_CLIENT_VERSION, 3, EGL_NONE];
            let context = eglCreateContext(display, config, null_mut(), version.as_ptr());
            if context.is_null() {
                return Err(egl_failure("making a context"));
            }
            let size = [EGL_WIDTH, 1, EGL_HEIGHT, 1, EGL_NONE];
            let surface = eglCreatePbufferSurface(display, config, size.as_ptr());
            if surface.is_null() {
                let failure = egl_failure("making a surface");
                eglDestroyContext(display, context);
                return Err(failure);
            }
            Ok(Self {
                display,
                surface,
                context,
                functions,
            })
        }
    }

    /// Runs `work` with this context current.
    pub(super) fn with<T>(
        &self,
        work: impl FnOnce(&Graphics<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        // SAFETY: the display, the surface and the context are open until `drop`.
        let is_current =
            unsafe { eglMakeCurrent(self.display, self.surface, self.surface, self.context) } != 0;
        if !is_current {
            return Err(egl_failure("making the context current"));
        }
        let outcome = work(&Graphics { context: self });
        // SAFETY: as above; leaves the thread without a context.
        unsafe { eglMakeCurrent(self.display, null_mut(), null_mut(), null_mut()) };
        outcome
    }
}

impl Drop for GraphicsContext {
    fn drop(&mut self) {
        // SAFETY: both were made by `new`, and nothing uses them any more.
        unsafe {
            eglDestroySurface(self.display, self.surface);
            eglDestroyContext(self.display, self.context);
        }
    }
}

/// A program of the GPU, deleted with its context.
#[derive(Debug, Clone, Copy)]
pub(super) struct Program(u32);

/// A texture, deleted with [`Graphics::delete_texture`].
#[derive(Debug, Clone, Copy)]
pub(super) struct Texture(u32);

/// A picture that can be drawn on, then read as a texture.
#[derive(Debug, Clone, Copy)]
pub(super) struct Target {
    pub(super) texture: Texture,
    framebuffer: u32,
    width: c_int,
    height: c_int,
}

/// OpenGL while its context is current.
pub(super) struct Graphics<'context> {
    context: &'context GraphicsContext,
}

impl Graphics<'_> {
    /// Whether the driver has the extension called `name`.
    pub(super) fn has_extension(&self, name: &str) -> bool {
        // SAFETY: the context is current; the text belongs to the driver and lives
        // as long as the context.
        let extensions = unsafe {
            let text = glGetString(GL_EXTENSIONS);
            if text.is_null() {
                return false;
            }
            CStr::from_ptr(text).to_string_lossy()
        };
        extensions
            .split_ascii_whitespace()
            .any(|extension| extension == name)
    }

    /// Compiles a program from the text of its two shaders.
    pub(super) fn compile_program(&self, vertex: &str, fragment: &str) -> Result<Program, String> {
        let vertex = self.compile_shader(GL_VERTEX_SHADER, vertex)?;
        let fragment = self.compile_shader(GL_FRAGMENT_SHADER, fragment)?;
        // SAFETY: the context is current and both shaders exist; the message is
        // written into memory of the size given.
        unsafe {
            let program = glCreateProgram();
            glAttachShader(program, vertex);
            glAttachShader(program, fragment);
            glLinkProgram(program);
            glDeleteShader(vertex);
            glDeleteShader(fragment);
            let mut is_linked = 0;
            glGetProgramiv(program, GL_LINK_STATUS, &mut is_linked);
            if is_linked == 0 {
                let message = message_from(|size, text| {
                    glGetProgramInfoLog(program, size, null_mut(), text);
                });
                glDeleteProgram(program);
                return Err(format!("linking a GPU program: {message}"));
            }
            Ok(Program(program))
        }
    }

    fn compile_shader(&self, kind: u32, text: &str) -> Result<u32, String> {
        let length = c_int::try_from(text.len()).map_err(|_| "a shader too long".to_string())?;
        // SAFETY: the context is current; the text is given with its length, and the
        // message is written into memory of the size given.
        unsafe {
            let shader = glCreateShader(kind);
            glShaderSource(shader, 1, &text.as_ptr().cast(), &length);
            glCompileShader(shader);
            let mut is_compiled = 0;
            glGetShaderiv(shader, GL_COMPILE_STATUS, &mut is_compiled);
            if is_compiled == 0 {
                let message = message_from(|size, text| {
                    glGetShaderInfoLog(shader, size, null_mut(), text);
                });
                glDeleteShader(shader);
                return Err(format!("compiling a GPU program: {message}"));
            }
            Ok(shader)
        }
    }

    /// Uses `program` for what is set and drawn next.
    pub(super) fn use_program(&self, program: Program) {
        // SAFETY: the context is current and the program was linked.
        unsafe { glUseProgram(program.0) };
    }

    /// Gives whole numbers to the program in use: one, two or three.
    pub(super) fn set_whole_numbers(&self, program: Program, name: &CStr, values: &[c_int]) {
        // SAFETY: the context is current; an unknown name gives -1, which OpenGL
        // ignores.
        unsafe {
            let place = glGetUniformLocation(program.0, name.as_ptr());
            match *values {
                [first] => glUniform1i(place, first),
                [first, second] => glUniform2i(place, first, second),
                [first, second, third] => glUniform3i(place, first, second, third),
                _ => {}
            }
        }
    }

    /// Gives a list of numbers, or of vectors of up to four, to the program in use.
    pub(super) fn set_numbers<const LENGTH: usize>(
        &self,
        program: Program,
        name: &CStr,
        values: &[[f32; LENGTH]],
    ) {
        let count = c_int::try_from(values.len()).unwrap_or(0);
        let first = values.as_ptr().cast::<f32>();
        // SAFETY: as above; `first` points to `count` vectors of `LENGTH` numbers.
        unsafe {
            let place = glGetUniformLocation(program.0, name.as_ptr());
            match LENGTH {
                1 => glUniform1fv(place, count, first),
                2 => glUniform2fv(place, count, first),
                3 => glUniform3fv(place, count, first),
                4 => glUniform4fv(place, count, first),
                _ => {}
            }
        }
    }

    /// A texture of one row of numbers.
    pub(super) fn make_table(&self, numbers: &[f32]) -> Result<Texture, String> {
        let width = c_int::try_from(numbers.len()).map_err(|_| "a table too long".to_string())?;
        let texture = self.make_texture(GL_TEXTURE_2D, GL_NEAREST);
        // SAFETY: the context is current and the texture bound; `numbers` holds the
        // `width` numbers read.
        unsafe {
            glTexStorage2D(GL_TEXTURE_2D, 1, GL_R32F, width, 1);
            glTexSubImage2D(
                GL_TEXTURE_2D,
                0,
                0,
                0,
                width,
                1,
                GL_RED,
                GL_FLOAT,
                numbers.as_ptr().cast(),
            );
        }
        self.check("making a table")?;
        Ok(texture)
    }

    /// A texture that will show decoders' pictures.
    pub(super) fn make_external_texture(&self) -> Texture {
        self.make_texture(GL_TEXTURE_EXTERNAL_OES, GL_LINEAR)
    }

    fn make_texture(&self, kind: u32, filter: c_int) -> Texture {
        let mut name = 0;
        // SAFETY: the context is current; one name is written.
        unsafe {
            glGenTextures(1, &mut name);
            glActiveTexture(GL_TEXTURE0);
            glBindTexture(kind, name);
            glTexParameteri(kind, GL_TEXTURE_MIN_FILTER, filter);
            glTexParameteri(kind, GL_TEXTURE_MAG_FILTER, filter);
            glTexParameteri(kind, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
            glTexParameteri(kind, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
        }
        Texture(name)
    }

    pub(super) fn delete_texture(&self, texture: Texture) {
        // SAFETY: the context is current; one name is read.
        unsafe { glDeleteTextures(1, &texture.0) };
    }

    /// A picture to draw on.
    pub(super) fn make_target(
        &self,
        kind: PixelKind,
        width: u32,
        height: u32,
    ) -> Result<Target, String> {
        let (Ok(width), Ok(height)) = (c_int::try_from(width), c_int::try_from(height)) else {
            return Err("a picture too large for the GPU".to_string());
        };
        let texture = self.make_texture(GL_TEXTURE_2D, GL_NEAREST);
        let mut framebuffer = 0;
        // SAFETY: the context is current and the texture bound; one name is written.
        let status = unsafe {
            glTexStorage2D(GL_TEXTURE_2D, 1, kind as u32, width, height);
            glGenFramebuffers(1, &mut framebuffer);
            glBindFramebuffer(GL_FRAMEBUFFER, framebuffer);
            glFramebufferTexture2D(
                GL_FRAMEBUFFER,
                GL_COLOR_ATTACHMENT0,
                GL_TEXTURE_2D,
                texture.0,
                0,
            );
            glCheckFramebufferStatus(GL_FRAMEBUFFER)
        };
        let target = Target {
            texture,
            framebuffer,
            width,
            height,
        };
        if status != GL_FRAMEBUFFER_COMPLETE {
            self.delete_target(target);
            return Err(format!(
                "the GPU cannot draw on such a picture ({status:#x})"
            ));
        }
        self.check("making a picture to draw on")?;
        Ok(target)
    }

    pub(super) fn delete_target(&self, target: Target) {
        // SAFETY: the context is current; one name is read.
        unsafe { glDeleteFramebuffers(1, &target.framebuffer) };
        self.delete_texture(target.texture);
    }

    /// Lets the program in use read `texture` as its picture number `unit`.
    pub(super) fn show_texture(&self, unit: u32, texture: Texture) {
        // SAFETY: the context is current.
        unsafe {
            glActiveTexture(GL_TEXTURE0 + unit);
            glBindTexture(GL_TEXTURE_2D, texture.0);
        }
    }

    /// Runs `work` while the program's picture number 0 is `buffer`, seen through
    /// `texture`. The GPU must be done with it when `work` ends.
    pub(super) fn with_decoded_picture<T>(
        &self,
        texture: Texture,
        buffer: &HardwareBuffer,
        work: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let functions = &self.context.functions;
        // SAFETY: the context is current, and `buffer` is a buffer the caller holds
        // for the length of this call; the image made from it is destroyed before
        // the end.
        let image = unsafe {
            let client_buffer =
                (functions.get_native_client_buffer)(buffer.as_ptr().cast_const().cast());
            (functions.create_image)(
                self.context.display,
                null_mut(),
                EGL_NATIVE_BUFFER_ANDROID,
                client_buffer,
                null(),
            )
        };
        if image.is_null() {
            return Err(egl_failure("reading the decoder's picture"));
        }
        // SAFETY: as above.
        unsafe {
            glActiveTexture(GL_TEXTURE0);
            glBindTexture(GL_TEXTURE_EXTERNAL_OES, texture.0);
            (functions.image_target_texture)(GL_TEXTURE_EXTERNAL_OES, image);
        }
        let outcome = self
            .check("showing the decoder's picture")
            .and_then(|()| work());
        // SAFETY: as above.
        unsafe { (functions.destroy_image)(self.context.display, image) };
        outcome
    }

    /// Draws the whole of `target` with the program in use.
    pub(super) fn draw_on(&self, target: Target) {
        // SAFETY: the context is current; the vertex shader makes the triangle from
        // the vertices' numbers alone.
        unsafe {
            glBindFramebuffer(GL_FRAMEBUFFER, target.framebuffer);
            glViewport(0, 0, target.width, target.height);
            // On by default: it would add noise to the samples.
            glDisable(GL_DITHER);
            glDrawArrays(GL_TRIANGLES, 0, 3);
        }
    }

    /// Waits for the GPU and copies the bytes of `target`, made of four bytes a
    /// pixel, into `bytes`, row by row.
    pub(super) fn read_back(&self, target: Target, bytes: &mut Vec<u8>) -> Result<(), String> {
        let length = usize::try_from(target.width).unwrap_or(0)
            * usize::try_from(target.height).unwrap_or(0)
            * 4;
        bytes.resize(length, 0);
        // SAFETY: the context is current; `bytes` has room for the four bytes of each
        // pixel, rows following each other.
        unsafe {
            glBindFramebuffer(GL_FRAMEBUFFER, target.framebuffer);
            glPixelStorei(GL_PACK_ALIGNMENT, 1);
            glReadPixels(
                0,
                0,
                target.width,
                target.height,
                GL_RGBA,
                GL_UNSIGNED_BYTE,
                bytes.as_mut_ptr().cast(),
            );
        }
        self.check("reading the picture back")
    }

    /// Fails when OpenGL noted an error since the last check.
    pub(super) fn check(&self, action: &str) -> Result<(), String> {
        // SAFETY: the context is current.
        match unsafe { glGetError() } {
            GL_NO_ERROR => Ok(()),
            error => Err(format!("{action}: OpenGL error {error:#x}")),
        }
    }
}

/// An extension's function.
fn extension_function(name: &CStr) -> Result<*mut c_void, String> {
    // SAFETY: the name ends with NUL.
    let function = unsafe { eglGetProcAddress(name.as_ptr()) };
    if function.is_null() {
        return Err(format!("this phone has no {}", name.to_string_lossy()));
    }
    Ok(function)
}

fn egl_failure(action: &str) -> String {
    // SAFETY: a plain call.
    format!("{action}: EGL error {:#x}", unsafe { eglGetError() })
}

/// The message `write` leaves in the memory it is given, with its size.
fn message_from(write: impl FnOnce(c_int, *mut c_char)) -> String {
    const LONGEST_MESSAGE: usize = 2000;
    let mut text = vec![0_u8; LONGEST_MESSAGE];
    write(LONGEST_MESSAGE as c_int, text.as_mut_ptr().cast());
    CString::from_vec_with_nul(
        text.iter()
            .copied()
            .take_while(|byte| *byte != 0)
            .chain([0])
            .collect(),
    )
    .map(|message| message.to_string_lossy().trim().to_string())
    .unwrap_or_default()
}
