//! An empty graph of sound filters that works on the caller's thread.
//!
//! FFmpeg gives every graph a thread per processor, started with its first filter and
//! ended with the graph, for filters that cut pictures into slices. Those of a clip's
//! sound never use them, and starting and ending sixteen threads takes longer than
//! reading the sound of a short range, above all while other programs keep the
//! processors busy.
//!
//! `ffmpeg-next` cannot set this number: this module opts out of the workspace's
//! `unsafe` ban to set that single field.

#![allow(unsafe_code)]

use ffmpeg_next::filter::Graph;

/// A graph without filters yet, whose filters will not start any thread.
pub(super) fn new_sound_filter_graph() -> Graph {
    let mut graph = Graph::new();
    // SAFETY: `graph` holds a graph just allocated, and `nb_threads` is meant to be set
    // by its owner before the first filter is added.
    unsafe {
        (*graph.as_mut_ptr()).nb_threads = 1;
    }
    graph
}
