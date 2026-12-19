//! Parakeet and Silero on Apple's Neural Engine, through the Swift in `app/mac`.

use std::{
    ffi::{CStr, c_char, c_void},
    ptr,
};

use crate::voice::{Ears, Progress, Sense};

type Report<'a> = &'a (dyn Fn(Progress) + Sync);

unsafe extern "C" {
    fn ears_load(context: *const c_void, progress: extern "C" fn(*const c_void, f64), problem: *mut *mut c_char) -> *mut c_void;
    fn ears_transcribe(ears: *mut c_void, sound: *const f32, count: usize, is_problem: *mut bool) -> *mut c_char;
    fn ears_sense(ears: *mut c_void) -> *mut c_void;
    fn ears_voice(sense: *mut c_void, block: *const f32, count: usize) -> f32;
    fn ears_release(object: *mut c_void);
    fn free(text: *mut c_void);
}

/// An object that belongs to Swift. Both kinds may be used from any thread.
struct Object(*mut c_void);

unsafe impl Send for Object {}
unsafe impl Sync for Object {}

impl Drop for Object {
    fn drop(&mut self) {
        unsafe { ears_release(self.0) }
    }
}

pub struct Fluid(Object);

impl Fluid {
    pub fn load(progress: Report) -> Result<Self, String> {
        extern "C" fn pass_on(context: *const c_void, done: f64) {
            unsafe { (*context.cast::<Report>())(Progress { part: done, bytes: None }) }
        }
        let mut problem = ptr::null_mut();
        let ears = unsafe { ears_load((&raw const progress).cast(), pass_on, &mut problem) };
        if ears.is_null() { Err(unsafe { text(problem) }) } else { Ok(Self(Object(ears))) }
    }
}

impl Ears for Fluid {
    fn transcribe(&self, sound: &[f32]) -> Result<String, String> {
        let mut is_problem = false;
        let text = unsafe { text(ears_transcribe(self.0.0, sound.as_ptr(), sound.len(), &mut is_problem)) };
        if is_problem { Err(text) } else { Ok(text) }
    }

    fn sense(&self) -> Box<dyn Sense> {
        Box::new(Stream(Object(unsafe { ears_sense(self.0.0) })))
    }
}

struct Stream(Object);

impl Sense for Stream {
    fn voice(&mut self, block: &[f32]) -> Option<f32> {
        Some(unsafe { ears_voice(self.0.0, block.as_ptr(), block.len()) }).filter(|chance| *chance >= 0.0)
    }
}

unsafe fn text(from: *mut c_char) -> String {
    unsafe {
        let text = CStr::from_ptr(from).to_string_lossy().into_owned();
        free(from.cast());
        text
    }
}
