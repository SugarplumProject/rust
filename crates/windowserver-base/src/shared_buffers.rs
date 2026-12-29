//! The shared buffers that apps draw their windows into: which pair a window has, and how much memory the contents of each
//! process's windows take. Making and dropping the memory is the caller's part ([`Backings`](crate::Backings)).

use rustc_hash::FxHashMap;
use sugarplum_ipc::BUFFERS_PER_WINDOW;
use sugarplum_models::{BufferId, ConnectionId, PixelSize, Rows, Stride};

use crate::WindowKey;
use crate::limits::MAX_CONTENT_BYTES_PER_PROCESS;

/// The two buffers of a window. What a presenter says of a buffer is checked against this, and nothing of it comes from the
/// presenter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BufferPair {
    /// The buffers' ids.
    pub ids: [BufferId; BUFFERS_PER_WINDOW],
    /// The size of the frames they hold, in packed rows.
    pub size: PixelSize,
    /// The connection that asked for them, which draws the frames.
    pub presenter: ConnectionId,
}

impl BufferPair {
    /// The size of one of the buffers in bytes.
    pub(crate) const fn buffer_bytes(self) -> usize {
        frame_bytes(self.size)
    }
}

/// The bytes of a frame in packed rows.
const fn frame_bytes(size: PixelSize) -> usize {
    Rows::all(size).bytes(Stride::packed(size.width)).end
}

/// The pairs of all windows.
#[derive(Default)]
pub(crate) struct SharedBuffers {
    pairs: FxHashMap<WindowKey, BufferPair>,
    /// The newest id. None is used twice, so that a frame that crosses a new pair on its way never names one of its buffers.
    last: BufferId,
}

impl SharedBuffers {
    /// Choose the ids for a new pair of a window, for frames of `size` pixels that `presenter` draws. `None` if the contents of
    /// the windows of the window's process would take more than [`MAX_CONTENT_BYTES_PER_PROCESS`] with it. `others` are the
    /// other windows of the process, with the size of the copy that the server has of each. The window's own pair and copy do
    /// not count: the new ones replace them.
    pub(crate) fn plan(
        &mut self,
        presenter: ConnectionId,
        size: PixelSize,
        others: impl Iterator<Item = (WindowKey, PixelSize)>,
    ) -> Option<BufferPair> {
        let ids = std::array::from_fn(|_| {
            self.last = BufferId(self.last.0 + 1);
            self.last
        });
        // A window that has buffers can have a copy as large as one of them at any time.
        let with_pair = |pair: usize, copy: usize| {
            pair.saturating_mul(BUFFERS_PER_WINDOW)
                .saturating_add(copy.max(pair))
        };
        let bytes = others
            .map(|(other, copy)| {
                let pair = self.pairs.get(&other).map_or(0, |pair| pair.buffer_bytes());
                with_pair(pair, frame_bytes(copy))
            })
            .fold(with_pair(frame_bytes(size), 0), usize::saturating_add);
        (bytes <= MAX_CONTENT_BYTES_PER_PROCESS).then_some(BufferPair {
            ids,
            size,
            presenter,
        })
    }

    /// Give a window a pair. Returns the one that it had, whose memory the caller drops.
    pub(crate) fn insert(&mut self, key: WindowKey, pair: BufferPair) -> Option<BufferPair> {
        self.pairs.insert(key, pair)
    }

    /// The size of a frame in one of the window's own buffers. `None` if `presenter` has no such buffer of it (any more).
    pub(crate) fn frame_size(
        &self,
        key: WindowKey,
        presenter: ConnectionId,
        buffer: BufferId,
    ) -> Option<PixelSize> {
        let pair = self.pair(key)?;
        (pair.presenter == presenter && pair.ids.contains(&buffer)).then_some(pair.size)
    }

    /// The window's pair, if it has one.
    pub(crate) fn pair(&self, key: WindowKey) -> Option<BufferPair> {
        self.pairs.get(&key).copied()
    }

    /// Forget a window. Returns its pair, whose memory the caller drops.
    pub(crate) fn forget_window(&mut self, key: WindowKey) -> Option<BufferPair> {
        self.pairs.remove(&key)
    }

    /// Forget the pairs of a presenter. Returns them, whose memory the caller drops.
    pub(crate) fn forget_presenter(&mut self, presenter: ConnectionId) -> Vec<BufferPair> {
        self.pairs
            .extract_if(|_, pair| pair.presenter == presenter)
            .map(|(_, pair)| pair)
            .collect()
    }
}
