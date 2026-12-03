// Copyright 2026 Joseph Anthony Abbott III
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Declarations for macOS: the Objective-C runtime, and the frameworks whose
//! classes the platform uses.

pub mod appkit;
pub mod foundation;
pub mod hitoolbox;
pub mod objc;
pub mod pthread;

#[cfg(test)]
mod tests {
    use core::ffi::CStr;
    use std::env;
    use std::io::{self, Write};
    use std::process::Command;

    use crate::macos::foundation::{CGFloat, NSPoint, NSRect, NSSize, NSUInteger};
    use crate::macos::objc::{
        Class, Id, Sel, objc_autoreleasePoolPop, objc_autoreleasePoolPush, objc_getClass,
        objc_object, sel_registerName,
    };
    use crate::msg_send;

    fn class(name: &CStr) -> Id {
        // SAFETY: the name is a C string.
        let class: Class = unsafe { objc_getClass(name.as_ptr()) };
        assert!(!class.is_null(), "{name:?}");
        class.cast::<objc_object>()
    }

    fn sel(name: &CStr) -> Sel {
        // SAFETY: the name is a C string.
        unsafe { sel_registerName(name.as_ptr()) }
    }

    #[test]
    fn a_message_takes_and_returns_a_double() {
        let pool = objc_autoreleasePoolPush();
        // SAFETY: `+[NSNumber numberWithDouble:(double)]` returns an
        // autoreleased number, which the pool keeps while it is used.
        let number = unsafe {
            msg_send![class(c"NSNumber"), sel(c"numberWithDouble:"), (2.5 => CGFloat) -> Id]
        };
        assert!(!number.is_null());
        // SAFETY: `-[NSNumber doubleValue]` takes nothing and returns a
        // `double`.
        let value = unsafe { msg_send![number, sel(c"doubleValue"), () -> CGFloat] };
        assert_eq!(value, 2.5);
        // SAFETY: the token came from the push above, on this thread.
        unsafe { objc_autoreleasePoolPop(pool) };
    }

    #[test]
    fn a_message_takes_and_returns_a_rect() {
        // A rect is 32 bytes, which x86_64 returns through memory: this is
        // the `objc_msgSend_stret` path there, and the plain one on arm64.
        let rect = NSRect {
            origin: NSPoint { x: 1.0, y: 2.0 },
            size: NSSize {
                width: 3.0,
                height: 4.0,
            },
        };
        let pool = objc_autoreleasePoolPush();
        // SAFETY: `+[NSValue valueWithRect:(NSRect)]` returns an autoreleased
        // value, which the pool keeps while it is used.
        let value =
            unsafe { msg_send![class(c"NSValue"), sel(c"valueWithRect:"), (rect => NSRect) -> Id] };
        assert!(!value.is_null());
        // SAFETY: `-[NSValue rectValue]` takes nothing and returns an
        // `NSRect`.
        let back = unsafe { msg_send![value, sel(c"rectValue"), () -> NSRect] };
        assert_eq!(back, rect);
        // SAFETY: as above.
        unsafe { objc_autoreleasePoolPop(pool) };
    }

    #[test]
    fn an_object_is_made_and_released() {
        let object_class = class(c"NSObject");
        // SAFETY: `+alloc` takes nothing and returns a new object.
        let blank = unsafe { msg_send![object_class, sel(c"alloc"), () -> Id] };
        // SAFETY: `-init` takes nothing and returns the object, with a
        // reference for us.
        let object = unsafe { msg_send![blank, sel(c"init"), () -> Id] };
        assert!(!object.is_null());
        // SAFETY: `-class` takes nothing and returns the object's class.
        let its_class = unsafe { msg_send![object, sel(c"class"), () -> Class] };
        assert_eq!(its_class.cast::<objc_object>(), object_class);
        // SAFETY: `-release` gives up our reference, and takes and returns
        // nothing.
        unsafe { msg_send![object, sel(c"release"), () -> ()] };
    }

    /// Set when the test binary runs as the child of
    /// [`an_exception_a_method_raises_unwinds_through_its_message`].
    const EXCEPTION_CHILD: &str = "NADIR_SYS_EXCEPTION_CHILD";
    /// What the child writes when its guard is dropped.
    const DROPPED: &str = "nadir-sys: the guard was dropped";
    /// What the child writes if the message returns, which it must not.
    const RETURNED: &str = "nadir-sys: the message returned";

    #[test]
    fn an_exception_a_method_raises_unwinds_through_its_message() {
        if env::var_os(EXCEPTION_CHILD).is_some() {
            raise_through_a_message();
            return;
        }
        let output = Command::new(env::current_exe().expect("the test binary"))
            .args([
                "macos::tests::an_exception_a_method_raises_unwinds_through_its_message",
                "--exact",
                "--nocapture",
                "--test-threads",
                "1",
            ])
            .env(EXCEPTION_CHILD, "1")
            .output()
            .expect("run the child");
        let stderr = String::from_utf8_lossy(&output.stderr);
        // The exception ran the destructor of the frame that sent the
        // message, which a call that may not unwind would have skipped...
        assert!(stderr.contains(DROPPED), "{stderr}");
        // ...and Rust, which cannot catch it, then ended the child.
        assert!(!stderr.contains(RETURNED), "{stderr}");
        assert!(!output.status.success(), "{stderr}");
    }

    /// Sends a message whose method raises `NSRangeException`, with a guard
    /// on the stack that says when it is dropped.
    fn raise_through_a_message() {
        struct Guard;
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = writeln!(io::stderr(), "{DROPPED}");
            }
        }
        let _guard = Guard;
        // SAFETY: `+[NSArray array]` takes nothing and returns an empty
        // array that the process's autorelease machinery keeps; the child
        // ends before it would be freed.
        let empty = unsafe { msg_send![class(c"NSArray"), sel(c"array"), () -> Id] };
        // SAFETY: `-[NSArray objectAtIndex:(NSUInteger)]` returns an object.
        // Past the end, as 0 is here, it raises `NSRangeException`, which
        // unwinds through `msg_send!`'s `C-unwind` call.
        let _ = unsafe { msg_send![empty, sel(c"objectAtIndex:"), (0 => NSUInteger) -> Id] };
        let _ = writeln!(io::stderr(), "{RETURNED}");
    }
}
