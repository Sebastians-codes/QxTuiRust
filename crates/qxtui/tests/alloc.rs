//! What a frame must not do: allocate. A test binary of its own, for the counting allocator.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use qxtui::Rect;
use qxtui::render::CellBuffer;
use qxtui::render::status_line::{StatusItem, StatusLine};

struct Counting;

thread_local! {
    // by thread, so that tests running beside each other don't count each other's
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

fn count() {
    // a thread that is ending has no counter left, and no test running
    let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
}

// SAFETY: every call is the system allocator's, with the same arguments.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller's promises are System's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn allocations(run: impl FnOnce()) -> u64 {
    let before = ALLOCATIONS.get();
    run();
    ALLOCATIONS.get() - before
}

#[test]
fn a_status_line_that_fits_is_painted_without_allocating() {
    let item = |text: &str, priority| StatusItem { priority, ..StatusItem::new(text) };
    let left = [item(" NORMAL ", 10), item("", 3), item(" a.cs ", 9)];
    let right = [item("Ln 1, Col 1 ", 8), item("C# ", 4)];
    let line = StatusLine { left: &left, right: &right, ..StatusLine::default() };
    let mut buf = CellBuffer::new(40, 1);
    let clip = Rect::new(0, 0, 40, 1);
    line.paint(&mut buf, clip, 0, 0, 40);
    let made = allocations(|| {
        for _ in 0..100 {
            line.paint(&mut buf, clip, 0, 0, 40);
        }
    });
    assert_eq!(made, 0);
}
