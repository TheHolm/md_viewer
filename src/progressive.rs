//! Progressive, parallel rendering of a document's graphics.
//!
//! Opening a document no longer waits for every formula and diagram: the
//! graphics are numbered in document order ([`jobs`]), rendered by a pool of
//! worker threads ([`Pool`]) that works through them in that order, and the
//! GUI appends each block to the page as soon as it and every block before
//! it are complete ([`Progress`]). Content is only ever added at the end, so
//! nothing already on the page moves when a graphic arrives - unless a block
//! waited [`STALL_MS`] for a slow graphic and was put on the page without it
//! ([`Progress::force_next`]). The page is revealed once the first screen is
//! full ([`Phase`]).
//!
//! Zooming re-renders the graphics through the same pool, visible ones
//! first ([`zoom_order`]); results of an older run are told apart by a
//! generation number and dropped.

use crate::graphics::{Cache, Graphic, Image, RasterSettings, Rendered};
use crate::{Block, ImageState, Inline};
use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Calls `visit` for every graphic in `blocks`, in document order (formulas
/// and local images in text, then formulas and images in table cells row by
/// row, then diagrams), with the index of the block it is in, what to render,
/// and where its result goes. Images that are not local files are skipped.
pub fn for_each_graphic(
    blocks: &mut [Block],
    mut visit: impl FnMut(usize, Graphic, &mut Option<Rendered>),
) {
    for_each_located(blocks, |block, _, graphic, image| {
        visit(block, graphic, image)
    });
}

/// Where a graphic is within its block, so its result can be stored
/// without walking the document (see [`place`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Location {
    /// The table cell it is in, as (row, column) with row 0 the header and
    /// row `r + 1` the table's row `r`; `None` outside a table.
    pub cell: Option<(usize, usize)>,
    /// Its index among the inlines of its text block or cell; `None` for a
    /// diagram (the whole block).
    pub inline: Option<usize>,
}

/// [`for_each_graphic`], also telling where in its block each graphic is.
fn for_each_located(
    blocks: &mut [Block],
    mut visit: impl FnMut(usize, Location, Graphic, &mut Option<Rendered>),
) {
    for (index, block) in blocks.iter_mut().enumerate() {
        match block {
            Block::Text(inlines) => visit_inlines(index, None, inlines, true, true, &mut visit),
            Block::Table(table) => {
                let rows = std::iter::once(&mut table.header).chain(table.rows.iter_mut());
                for (row, cells) in rows.enumerate() {
                    for (column, cell) in cells.iter_mut().enumerate() {
                        // A table cell is a single line, so its images are
                        // always inline, never standalone.
                        let at = Some((row, column));
                        visit_inlines(index, at, cell, true, false, &mut visit);
                    }
                }
            }
            Block::Mermaid(diagram) => {
                let graphic = Graphic::Diagram {
                    source: diagram.source.clone(),
                };
                let location = Location {
                    cell: None,
                    inline: None,
                };
                visit(index, location, graphic, &mut diagram.image);
            }
            Block::Code(_) => {}
        }
    }
}

/// Visits the formulas among `inlines`, and - when `images` is true - the
/// local images too (see [`for_each_graphic`]). An image is marked standalone
/// only when `allow_standalone` is true (text blocks) and it is alone on its
/// line; images in table cells are always inline.
fn visit_inlines(
    index: usize,
    cell: Option<(usize, usize)>,
    inlines: &mut [Inline],
    images: bool,
    allow_standalone: bool,
    visit: &mut impl FnMut(usize, Location, Graphic, &mut Option<Rendered>),
) {
    let standalone: Vec<bool> = (0..inlines.len())
        .map(|at| {
            allow_standalone
                && images
                && matches!(inlines[at], Inline::Image(_))
                && crate::image_is_standalone(inlines, at)
        })
        .collect();
    for (at, inline) in inlines.iter_mut().enumerate() {
        let location = Location {
            cell,
            inline: Some(at),
        };
        match inline {
            Inline::Math(math) => {
                let graphic = Graphic::Math {
                    tex: math.tex.clone(),
                    display: math.display,
                };
                visit(index, location, graphic, &mut math.image);
            }
            Inline::Image(image) if images => {
                if let ImageState::Local(path) = &image.state {
                    let graphic = Graphic::Image {
                        path: path.clone(),
                        inline: !standalone[at],
                    };
                    visit(index, location, graphic, &mut image.image);
                }
            }
            _ => {}
        }
    }
}

/// One graphic to render, identified by its position in document order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// The graphic's number in document order, starting at 0.
    pub id: usize,
    /// The index of the block the graphic is in.
    pub block: usize,
    /// Where in the block it is.
    pub location: Location,
    /// What to render.
    pub graphic: Graphic,
}

/// Every graphic in `blocks` as a job, in document order.
pub fn jobs(blocks: &mut [Block]) -> Vec<Job> {
    let mut jobs = Vec::new();
    for_each_located(blocks, |block, location, graphic, _| {
        jobs.push(Job {
            id: jobs.len(),
            block,
            location,
            graphic,
        });
    });
    jobs
}

/// Stores `rendered` as the result of the graphic at `location` in block
/// `block` (see [`Job`]), going straight there rather than walking the
/// document. Returns false (and stores nothing) if no graphic is there.
pub fn place(blocks: &mut [Block], block: usize, location: Location, rendered: Rendered) -> bool {
    let Some(target) = blocks.get_mut(block) else {
        return false;
    };
    let inlines = match (target, location.cell, location.inline) {
        (Block::Mermaid(diagram), None, None) => {
            diagram.image = Some(rendered);
            return true;
        }
        (Block::Text(inlines), None, Some(_)) => inlines,
        (Block::Table(table), Some((row, column)), Some(_)) => {
            let cells = if row == 0 {
                Some(&mut table.header)
            } else {
                table.rows.get_mut(row - 1)
            };
            match cells.and_then(|cells| cells.get_mut(column)) {
                Some(cell) => cell,
                None => return false,
            }
        }
        _ => return false,
    };
    match location.inline.and_then(|at| inlines.get_mut(at)) {
        Some(Inline::Math(math)) => math.image = Some(rendered),
        Some(Inline::Image(image)) if matches!(image.state, ImageState::Local(_)) => {
            image.image = Some(rendered)
        }
        _ => return false,
    }
    true
}

/// Forgets the rendered graphics of `block` (they become `None` again),
/// once the block is on the page: its widgets hold what they show, so the
/// parsed document need not keep a reference to every picture's pixels.
pub fn clear_graphics(block: &mut Block) {
    for_each_graphic(std::slice::from_mut(block), |_, _, image| *image = None);
}

/// One graphic on the page, as the memory budget sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Held {
    /// The graphic's id.
    pub id: usize,
    /// Identifies its pixel buffer: graphics sharing a buffer (the same
    /// formula shown many times) have the same key and count once.
    pub key: usize,
    /// The bytes of the buffer.
    pub bytes: usize,
    /// How far it is from the view (see
    /// [`crate::layout::distance_from_view`]); 0 when on or near it.
    pub distance: f64,
    /// When it was put on the page (larger is newer).
    pub arrived: u64,
}

/// The result to store for a graphic whose block is not on the page yet,
/// given the bytes the page holds (`held`), the bytes already stored for
/// other blocks not on the page (`waiting`) and the document's `budget`:
/// `rendered` itself if its pixels fit as well, otherwise the image
/// without its pixels ([`without_pixels`]). The block then goes on the
/// page with a spinner of the right size in the graphic's place, and the
/// graphic is drawn again once it is near the view and there is room, as
/// for a graphic dropped from the page. Without this, the graphics of a
/// block waiting for one more of them were not counted against the budget
/// at all: many large pictures in one paragraph could hold many times the
/// budget.
pub fn store_waiting(rendered: Rendered, held: usize, waiting: usize, budget: usize) -> Rendered {
    match rendered {
        Ok(image)
            if held
                .saturating_add(waiting)
                .saturating_add(image.pixels.len())
                > budget =>
        {
            Ok(without_pixels(&image))
        }
        other => other,
    }
}

/// `image` with no pixels: its size, depth, labels and zoom limit only
/// (see [`store_waiting`]); [`has_pixels`] tells it apart.
pub fn without_pixels(image: &Image) -> Image {
    Image {
        pixels: Arc::new(Vec::new()),
        ..image.clone()
    }
}

/// False for an image stored without its pixels ([`without_pixels`]);
/// every rendered image has at least one pixel.
pub fn has_pixels(image: &Image) -> bool {
    !image.pixels.is_empty()
}

/// The bytes `held` graphics hold, each shared buffer counted once.
pub fn held_bytes(held: &[Held]) -> usize {
    let mut seen = std::collections::HashSet::new();
    held.iter()
        .filter(|graphic| seen.insert(graphic.key))
        .map(|graphic| graphic.bytes)
        .sum()
}

/// What to do so the `held` graphics fit in `budget` bytes: which to drop
/// (pixels freed, a spinner in their place, drawn again when near the view)
/// and which to show as over the document's memory limit.
///
/// Buffers are dropped whole, the farthest first: a buffer's distance is
/// that of its graphic nearest the view, and one with a graphic on or near
/// the view (distance 0) is never dropped. If what remains still exceeds
/// the budget, the newest buffers near the view are limited (all their
/// graphics) until it fits.
pub fn plan_budget(held: &[Held], budget: usize) -> (Vec<usize>, Vec<usize>) {
    let mut total = held_bytes(held);
    if total <= budget {
        return (Vec::new(), Vec::new());
    }
    // Buffers by key: bytes, nearest distance, newest arrival, ids.
    let mut buffers: Vec<(usize, usize, f64, u64, Vec<usize>)> = Vec::new();
    for graphic in held {
        match buffers.iter_mut().find(|buffer| buffer.0 == graphic.key) {
            Some(buffer) => {
                buffer.2 = buffer.2.min(graphic.distance);
                buffer.3 = buffer.3.max(graphic.arrived);
                buffer.4.push(graphic.id);
            }
            None => buffers.push((
                graphic.key,
                graphic.bytes,
                graphic.distance,
                graphic.arrived,
                vec![graphic.id],
            )),
        }
    }
    let (mut far, mut near): (Vec<_>, Vec<_>) =
        buffers.into_iter().partition(|buffer| buffer.2 > 0.0);
    far.sort_by(|a, b| b.2.total_cmp(&a.2));
    near.sort_by_key(|buffer| std::cmp::Reverse(buffer.3));
    let mut take = |list: Vec<(usize, usize, f64, u64, Vec<usize>)>| {
        let mut ids = Vec::new();
        for (_, bytes, _, _, members) in list {
            if total <= budget {
                break;
            }
            if bytes == 0 {
                continue;
            }
            total = total.saturating_sub(bytes);
            ids.extend(members);
        }
        ids
    };
    let drops = take(far);
    let limited = take(near);
    (drops, limited)
}

/// Tracks which graphics have been rendered and which blocks are on the
/// page. Blocks go on the page strictly in order, and normally only once all
/// of their graphics are rendered, so nothing on the page moves; a block
/// held back too long by a slow graphic can be put on the page without it
/// ([`Progress::force_next`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    /// The block each graphic (by id) belongs to.
    block_of: Vec<usize>,
    /// Whether each graphic (by id) has its result.
    rendered: Vec<bool>,
    /// How many of each block's graphics are still missing.
    missing: Vec<usize>,
    /// How many blocks, from the start, are on the page.
    shown: usize,
}

impl Progress {
    /// Starts tracking a document of `blocks` blocks whose graphics are
    /// `jobs` (as returned by [`jobs`]); nothing is shown or rendered yet.
    pub fn new(blocks: usize, jobs: &[Job]) -> Self {
        let mut missing = vec![0; blocks];
        for job in jobs {
            missing[job.block] += 1;
        }
        Progress {
            block_of: jobs.iter().map(|job| job.block).collect(),
            rendered: vec![false; jobs.len()],
            missing,
            shown: 0,
        }
    }

    /// Records that graphic `id` has its result. Recording the same graphic
    /// twice, or an unknown one, changes nothing.
    pub fn complete(&mut self, id: usize) {
        let Some(rendered) = self.rendered.get_mut(id) else {
            return;
        };
        if !*rendered {
            *rendered = true;
            self.missing[self.block_of[id]] -= 1;
        }
    }

    /// True if graphic `id` is in a block already on the page.
    pub fn is_shown(&self, id: usize) -> bool {
        self.block_of
            .get(id)
            .is_some_and(|block| *block < self.shown)
    }

    /// The blocks that can go on the page now: the complete blocks directly
    /// after the ones already shown. They count as shown from now on.
    pub fn take_ready(&mut self) -> Range<usize> {
        let start = self.shown;
        while self.shown < self.missing.len() && self.missing[self.shown] == 0 {
            self.shown += 1;
        }
        start..self.shown
    }

    /// Puts the next block on the page even though some of its graphics
    /// are still missing, and returns its index (`None` once every block is
    /// shown). Used when a graphic is slow ([`STALL_MS`]): the block goes on
    /// the page with a spinner in place of each missing graphic, which is
    /// filled in when it arrives, so one slow file does not hold back the
    /// rest of the document. Graphics completed later in a block shown this
    /// way are still recorded by [`Progress::complete`].
    pub fn force_next(&mut self) -> Option<usize> {
        if self.all_shown() {
            return None;
        }
        self.shown += 1;
        Some(self.shown - 1)
    }

    /// True once every block is on the page.
    pub fn all_shown(&self) -> bool {
        self.shown == self.missing.len()
    }

    /// How many blocks, from the start, are on the page.
    pub fn shown(&self) -> usize {
        self.shown
    }

    /// Forgets the results of every graphic not on the page yet, but only up
    /// to `frontier` (the number of graphics submitted for this run; graphics
    /// beyond it were never rendered). Their earlier results no longer count
    /// and they are returned, in order, to be rendered again. Graphics beyond
    /// the frontier are left untouched, to be rendered lazily when scrolled
    /// near.
    pub fn reset_unshown(&mut self, frontier: usize) -> Vec<usize> {
        let mut reset = Vec::new();
        for id in 0..frontier.min(self.rendered.len()) {
            if !self.is_shown(id) {
                if self.rendered[id] {
                    self.rendered[id] = false;
                    self.missing[self.block_of[id]] += 1;
                }
                reset.push(id);
            }
        }
        reset
    }
}

/// The order graphics are re-rendered in after a zoom: the ones on the page
/// from the first visible one on, then those not on the page yet (needed
/// before more of the page can appear), then those above the visible part.
///
/// `shown` lists the graphics on the page with their position (any value
/// that grows through the document, e.g. a text buffer offset), in document
/// order; `first_visible` is the position at the top of the window.
pub fn zoom_order(shown: &[(usize, i32)], first_visible: i32, unshown: &[usize]) -> Vec<usize> {
    let split = shown.partition_point(|(_, position)| *position < first_visible);
    shown[split..]
        .iter()
        .map(|(id, _)| *id)
        .chain(unshown.iter().copied())
        .chain(shown[..split].iter().map(|(id, _)| *id))
        .collect()
}

/// How far loading a document has got, which decides what the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// The first screen is not full yet: the page is hidden behind a
    /// spinner in the middle of the window.
    FirstScreen,
    /// The page is visible and more is being added below it: a small
    /// spinner shows in the header bar.
    Background,
    /// Everything is on the page.
    Done,
}

impl Phase {
    /// The phase after an update: `Done` once every block is shown; out of
    /// `FirstScreen` once the page is at least as tall as the window (a
    /// window not laid out yet, 0 high, never counts as full). Loading never
    /// goes back to an earlier phase.
    pub fn next(self, all_shown: bool, page_height: f64, window_height: f64) -> Phase {
        if all_shown {
            Phase::Done
        } else if self == Phase::FirstScreen && window_height > 0.0 && page_height >= window_height
        {
            Phase::Background
        } else {
            self
        }
    }
}

/// How long, in milliseconds, the next block may wait for its graphics
/// (once they have all been handed to the workers) before it goes on the
/// page without them (see [`Progress::force_next`]), and how long a worker
/// may spend on one graphic before the pool counts it as stuck and starts
/// another worker in its place (see [`Pool::rescue`]).
pub const STALL_MS: u64 = 1000;

/// The stack size of a render worker thread. The renderers (usvg, resvg,
/// merman, mathra) recurse over the trees they build, each with its own
/// depth limit; the default 2 MiB of a spawned thread leaves little room
/// for a deep but allowed tree, and a stack overflow aborts the whole
/// viewer rather than failing one graphic.
pub const WORKER_STACK_BYTES: usize = 16 * 1024 * 1024;

/// The most workers a pool starts beyond its own to stand in for stuck ones
/// (see [`Pool::rescue`]), so a document full of files that never answer
/// cannot make the viewer start threads without end.
pub const MAX_EXTRA_WORKERS: usize = 16;

/// How long opening a document may take before the centre spinner appears,
/// in milliseconds, so it does not flash for documents that load at once.
pub const SPINNER_DELAY_MS: u64 = 150;

/// The number of worker threads to render `jobs` graphics with: one per
/// CPU (`cpus`), but no more than there are graphics, and at least one.
pub fn worker_count(cpus: usize, jobs: usize) -> usize {
    cpus.min(jobs).max(1)
}

/// Worker threads rendering a list of graphics in order.
///
/// The threads share one queue and take the next job from its front, so
/// graphics finish roughly in document order. Each result is passed to the
/// `deliver` callback (from a worker thread). The workers wait (rather than
/// finish) when the queue empties, so more jobs can be added with
/// [`Pool::submit`] - this is how lazy rendering hands out more work as the
/// user scrolls. Cancelling (or dropping the pool) stops the workers and
/// wakes any that are waiting; a result finished at that very moment may
/// still be delivered, so callers tag results with a generation and drop
/// stale ones.
///
/// A worker reading a file that never answers (a stalled network mount)
/// cannot be interrupted; [`Pool::rescue`] starts another worker in its
/// place so the rest of the document still renders.
pub struct Pool {
    /// The queue, wake-up channel and cancellation flag the workers share.
    shared: Arc<Shared>,
    /// Starts one more worker; dropped on cancelling, so a cancelled pool
    /// no longer holds the `deliver` callback (whose channel then closes
    /// once the workers are gone).
    spawn: std::cell::RefCell<Option<Box<dyn Fn()>>>,
}

/// The state the workers of a [`Pool`] share: the job queue, a condition
/// variable to wait on when it is empty, the cancellation flag and what
/// each worker is doing.
struct Shared {
    /// The jobs still to render, taken from the front.
    queue: Mutex<VecDeque<Job>>,
    /// Signalled when jobs are added or the pool is cancelled.
    condvar: Condvar,
    /// Set to stop the workers.
    cancelled: AtomicBool,
    /// The workers and when each started its current job.
    workers: Mutex<Workers>,
    /// How many workers the pool runs when none is stuck.
    target: usize,
    /// How long a worker may spend on one job before it counts as stuck.
    stuck_after: Duration,
}

/// The workers of a pool (see [`Shared::workers`]).
#[derive(Default)]
struct Workers {
    /// How many workers are running.
    live: usize,
    /// When each busy worker (by number) started its current job.
    busy: std::collections::HashMap<usize, Instant>,
    /// The number of the next worker started.
    next: usize,
}

impl Shared {
    /// Blocks until a job is available or the pool is cancelled, then returns
    /// it (`None` when cancelled).
    fn next_job(&self) -> Option<Job> {
        let mut queue = self
            .queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            if self.cancelled.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(job) = queue.pop_front() {
                return Some(job);
            }
            queue = self
                .condvar
                .wait(queue)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    /// Pushes `jobs` onto the back of the queue and wakes the workers.
    fn submit(&self, jobs: Vec<Job>) {
        if jobs.is_empty() {
            return;
        }
        self.queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend(jobs);
        self.condvar.notify_all();
    }

    /// Stops the workers and wakes any that are waiting for a job.
    ///
    /// The flag is set while holding the queue lock: a worker checks it and
    /// goes to sleep under that lock, so setting it unlocked could fall
    /// between the two, and the wake-up would be missed for good.
    fn cancel(&self) {
        let _queue = self
            .queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.cancelled.store(true, Ordering::Relaxed);
        self.condvar.notify_all();
    }

    /// The workers' bookkeeping, locked.
    fn workers(&self) -> std::sync::MutexGuard<'_, Workers> {
        self.workers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Registers a new worker and returns its number.
    fn join(&self) -> usize {
        let mut workers = self.workers();
        workers.live += 1;
        workers.next += 1;
        workers.next - 1
    }

    /// How many of `workers` have spent [`Shared::stuck_after`] or longer
    /// on their current job.
    fn stuck(&self, workers: &Workers) -> usize {
        workers
            .busy
            .values()
            .filter(|since| since.elapsed() >= self.stuck_after)
            .count()
    }

    /// Called by worker `number` when it finished a job: true if it should
    /// stop because the pool has more workers that are not stuck than it
    /// needs (one was started in its place while it was stuck).
    fn finished(&self, number: usize) -> bool {
        let mut workers = self.workers();
        workers.busy.remove(&number);
        if workers.live.saturating_sub(self.stuck(&workers)) > self.target {
            workers.live -= 1;
            return true;
        }
        false
    }

    /// Called by worker `number` when it stops for good.
    fn leave(&self, number: usize) {
        let mut workers = self.workers();
        workers.busy.remove(&number);
        workers.live = workers.live.saturating_sub(1);
    }
}

/// The body of one worker thread (number `number`): renders jobs until the
/// pool is cancelled, or until it finishes a job while the pool has more
/// workers than it needs.
fn work(
    shared: &Shared,
    number: usize,
    deliver: &(dyn Fn(usize, Rendered) + Send + Sync),
    render: &(dyn Fn(&Graphic) -> Rendered + Send + Sync),
) {
    loop {
        let Some(job) = shared.next_job() else {
            return shared.leave(number);
        };
        shared.workers().busy.insert(number, Instant::now());
        let rendered = render_caught(|| render(&job.graphic));
        if shared.cancelled.load(Ordering::Relaxed) {
            return shared.leave(number);
        }
        deliver(job.id, rendered);
        if shared.finished(number) {
            return;
        }
    }
}

impl Pool {
    /// Starts `threads` workers rendering `jobs` with `settings`, through
    /// the shared [`Cache`].
    pub fn start(
        jobs: Vec<Job>,
        settings: RasterSettings,
        threads: usize,
        deliver: impl Fn(usize, Rendered) + Send + Sync + 'static,
    ) -> Pool {
        Pool::start_with(jobs, threads, deliver, move |graphic| {
            Cache::shared().render(graphic, &settings)
        })
    }

    /// [`Pool::start`] with the function that renders a graphic given, so
    /// tests can make one fail. A panic in `render` (a bug in a renderer
    /// crate) is caught and delivered as an error, so the graphic shows its
    /// source or placeholder and loading still finishes.
    fn start_with(
        jobs: Vec<Job>,
        threads: usize,
        deliver: impl Fn(usize, Rendered) + Send + Sync + 'static,
        render: impl Fn(&Graphic) -> Rendered + Send + Sync + 'static,
    ) -> Pool {
        let stuck_after = Duration::from_millis(STALL_MS);
        Pool::start_stalling(jobs, threads, stuck_after, deliver, render)
    }

    /// [`Pool::start_with`], with a worker counting as stuck after
    /// `stuck_after` on one job (see [`Pool::rescue`]) instead of
    /// [`STALL_MS`], so tests need not wait.
    fn start_stalling(
        jobs: Vec<Job>,
        threads: usize,
        stuck_after: Duration,
        deliver: impl Fn(usize, Rendered) + Send + Sync + 'static,
        render: impl Fn(&Graphic) -> Rendered + Send + Sync + 'static,
    ) -> Pool {
        let threads = threads.max(1);
        let render: Arc<dyn Fn(&Graphic) -> Rendered + Send + Sync> = Arc::new(render);
        let deliver: Arc<dyn Fn(usize, Rendered) + Send + Sync> = Arc::new(deliver);
        let shared = Arc::new(Shared {
            queue: Mutex::new(VecDeque::from(jobs)),
            condvar: Condvar::new(),
            cancelled: AtomicBool::new(false),
            workers: Mutex::new(Workers::default()),
            target: threads,
            stuck_after,
        });
        let spawn = {
            let shared = shared.clone();
            move || {
                let (shared, deliver, render) = (shared.clone(), deliver.clone(), render.clone());
                let number = shared.join();
                let shared_for_errors = shared.clone();
                let spawned = std::thread::Builder::new()
                    .name("md-viewer-render".into())
                    .stack_size(WORKER_STACK_BYTES)
                    .spawn(move || work(&shared, number, &*deliver, &*render));
                if spawned.is_err() {
                    // No thread (out of resources): the others still work.
                    shared_for_errors.leave(number);
                }
            }
        };
        for _ in 0..threads {
            spawn();
        }
        Pool {
            shared,
            spawn: std::cell::RefCell::new(Some(Box::new(spawn))),
        }
    }

    /// Adds `jobs` to the back of the queue, waking the workers (see
    /// [`Pool`] for why they wait instead of finishing).
    pub fn submit(&self, jobs: Vec<Job>) {
        self.shared.submit(jobs);
    }

    /// Stops the workers (see [`Pool`] for results already on their way).
    pub fn cancel(&self) {
        self.shared.cancel();
        self.spawn.replace(None);
    }

    /// Starts a worker in place of each one stuck on a single job for
    /// [`STALL_MS`] or longer (a file that never answers), while jobs are
    /// waiting in the queue, so the rest of the document still renders. At
    /// most [`MAX_EXTRA_WORKERS`] workers are added beyond the pool's own;
    /// a stuck worker that finally finishes stops if it is no longer needed.
    /// Returns how many workers were started.
    pub fn rescue(&self) -> usize {
        let waiting = !self
            .shared
            .queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty();
        if !waiting {
            return 0;
        }
        let missing = {
            let workers = self.shared.workers();
            let stuck = self.shared.stuck(&workers);
            let healthy = workers.live.saturating_sub(stuck);
            let room = (self.shared.target + MAX_EXTRA_WORKERS).saturating_sub(workers.live);
            self.shared.target.saturating_sub(healthy).min(room)
        };
        let spawn = self.spawn.borrow();
        let Some(spawn) = spawn.as_ref() else {
            return 0;
        };
        for _ in 0..missing {
            spawn();
        }
        missing
    }

    /// How many workers are running.
    pub fn workers(&self) -> usize {
        self.shared.workers().live
    }
}

/// Runs `render`, turning a panic into an error naming its message.
fn render_caught(render: impl FnOnce() -> Rendered) -> Rendered {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(render)).unwrap_or_else(|payload| {
        let message = payload
            .downcast_ref::<&str>()
            .map(|text| text.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown error".to_string());
        Err(format!("renderer failed: {message}"))
    })
}

impl Drop for Pool {
    /// Dropping the pool cancels it.
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A math job with id `id`.
    fn job(id: usize) -> Job {
        Job {
            id,
            block: 0,
            location: Location {
                cell: None,
                inline: Some(id),
            },
            graphic: Graphic::Math {
                tex: format!("x_{id}"),
                display: false,
            },
        }
    }

    /// A panic is turned into an error with its message (a `&str` or a
    /// `String` payload); a normal result passes through.
    #[test]
    fn render_caught_turns_panics_into_errors() {
        assert_eq!(
            render_caught(|| Err("plain".to_string())),
            Err("plain".to_string())
        );
        assert_eq!(
            render_caught(|| panic!("boom")),
            Err("renderer failed: boom".to_string())
        );
        let n = 3;
        assert_eq!(
            render_caught(|| panic!("boom {n}")),
            Err("renderer failed: boom 3".to_string())
        );
        assert_eq!(
            render_caught(|| std::panic::panic_any(7_u8)),
            Err("renderer failed: unknown error".to_string())
        );
    }

    /// A job whose renderer panics is delivered as an error, and the worker
    /// carries on with the other jobs, so every job gets its result.
    #[test]
    fn panicking_job_is_delivered_as_an_error() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let sender = Mutex::new(sender);
        let jobs: Vec<Job> = (0..6).map(job).collect();
        let _pool = Pool::start_with(
            jobs,
            1,
            move |id, rendered| {
                let _ = sender.lock().unwrap().send((id, rendered));
            },
            |graphic| match graphic {
                Graphic::Math { tex, .. } if tex == "x_2" => panic!("bad formula"),
                _ => Err("not rendered in this test".to_string()),
            },
        );
        let mut results: Vec<(usize, Rendered)> = (0..6)
            .map(|_| receiver.recv_timeout(Duration::from_secs(10)).unwrap())
            .collect();
        results.sort_by_key(|(id, _)| *id);
        assert_eq!(
            results[2].1,
            Err("renderer failed: bad formula".to_string())
        );
        assert!(results
            .iter()
            .all(|(id, rendered)| *id == 2 || rendered.is_err()));
        assert_eq!(results.len(), 6);
    }

    /// Cancelling a pool whose workers are going to sleep on an empty
    /// queue stops every worker: each leaves the pool promptly. Repeated many times, since the race this guards against
    /// (a cancel landing between a worker's check and its wait) is rare.
    #[test]
    fn cancel_never_strands_a_waiting_worker() {
        for _ in 0..500 {
            let pool = Pool::start_with(Vec::new(), 2, |_, _| {}, |_| Err(String::new()));
            pool.cancel();
            let deadline = Instant::now() + Duration::from_secs(5);
            while pool.workers() > 0 {
                assert!(Instant::now() < deadline, "a worker never stopped");
                std::thread::yield_now();
            }
        }
    }

    /// Waits (up to ten seconds) until `done` is true.
    fn wait_for(done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// A worker stuck on one job (a file that never answers) gets a
    /// replacement once it has been busy long enough, so the jobs behind
    /// it are still delivered; when the stuck job finally finishes, its
    /// result is delivered too and the extra worker stops.
    #[test]
    fn rescue_replaces_a_stuck_worker() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let sender = Mutex::new(sender);
        let gate = Arc::new(AtomicBool::new(false));
        let open = gate.clone();
        let pool = Pool::start_stalling(
            (0..4).map(job).collect(),
            1,
            Duration::from_millis(20),
            move |id, _| {
                let _ = sender.lock().unwrap().send(id);
            },
            move |graphic| {
                if matches!(graphic, Graphic::Math { tex, .. } if tex == "x_0") {
                    while !open.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                }
                Err(String::new())
            },
        );
        wait_for(|| !pool.shared.workers().busy.is_empty());
        assert_eq!(pool.rescue(), 0, "not stuck long enough yet");
        std::thread::sleep(Duration::from_millis(40));
        assert_eq!(pool.rescue(), 1);
        assert_eq!(pool.workers(), 2);
        let mut ids: Vec<usize> = (0..3)
            .map(|_| receiver.recv_timeout(Duration::from_secs(10)).unwrap())
            .collect();
        ids.sort();
        assert_eq!(ids, vec![1, 2, 3]);
        assert_eq!(pool.rescue(), 0, "nothing is waiting in the queue");
        gate.store(true, Ordering::Relaxed);
        assert_eq!(receiver.recv_timeout(Duration::from_secs(10)).unwrap(), 0);
        wait_for(|| pool.workers() == 1);
    }

    /// However many workers get stuck, a pool adds at most
    /// [`MAX_EXTRA_WORKERS`] beyond its own; cancelling it lets every
    /// worker stop once its job returns.
    #[test]
    fn rescue_is_capped() {
        let gate = Arc::new(AtomicBool::new(false));
        let open = gate.clone();
        let pool = Pool::start_stalling(
            (0..40).map(job).collect(),
            2,
            Duration::ZERO,
            |_, _| {},
            move |_| {
                while !open.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(String::new())
            },
        );
        let mut started = 0;
        for _ in 0..100 {
            started += pool.rescue();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(started, MAX_EXTRA_WORKERS);
        assert_eq!(pool.workers(), 2 + MAX_EXTRA_WORKERS);
        pool.cancel();
        assert_eq!(pool.rescue(), 0, "a cancelled pool starts nothing");
        gate.store(true, Ordering::Relaxed);
        wait_for(|| pool.workers() == 0);
    }
}
