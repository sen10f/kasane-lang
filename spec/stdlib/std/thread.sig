type std.thread.JoinHandle[T: linear, A: alloc.alloc.Allocator] linear pub
    allocator: A
    native: usize
    result: *mut T
end std.thread.JoinHandle

impl[T: linear + core.marker.Send, A: alloc.alloc.Allocator + core.marker.Send] core.marker.Send for std.thread.JoinHandle<T, A>

fn std.thread.JoinHandle.join[T: linear, A: alloc.alloc.Allocator](self: std.thread.JoinHandle<T, A>) -> T uses [state] panics never pub
fn std.thread.sleep(milliseconds: u64) -> () uses [time.mono] panics never pub
fn std.thread.spawn[A: alloc.alloc.Allocator + core.marker.Send + 'static, F: linear + core.marker.Send + core.ops.FnOnce<(), T, E, P> + 'static, T: linear + core.marker.Send + 'static, E: uses, P: panics](allocator: A, f: F) -> std.thread.JoinHandle<T, A> uses [alloc, thread, E] panics may pub
fn std.thread.spawn_deep[A: alloc.alloc.Allocator + core.marker.Send + 'static, F: linear + core.marker.Send + core.ops.FnOnce<(), T, E, P> + 'static, T: linear + core.marker.Send + 'static, E: uses, P: panics](allocator: A, f: F, depth: usize) -> std.thread.JoinHandle<T, A> uses [alloc, thread, E] panics may pub
fn std.thread.yield_now() -> () uses [] panics never pub
