// Knowing when the GPU has really drawn a frame.
//
// WebGL calls only queue commands: `texImage2D` and `drawArrays` return long
// before the planes are uploaded and the frame drawn (in Android's web view, by
// the GPU thread of the app's process), so timing the calls says nothing about
// the upload. A fence queued after the draw is signalled once the GPU has done
// everything before it. WebGL only updates a fence's state between tasks, so it
// is polled with MessageChannel tasks: `setTimeout` waits at least 4 ms once
// nested, too coarse for times of a few milliseconds.

/** Watches the GPU of one WebGL context. */
export interface GpuCompletionWatcher {
  /**
   * Resolves with `now()` once the GPU has finished every command queued so
   * far, or with `NaN` when that cannot be known (no fence, context lost, no
   * answer within a second).
   */
  afterQueuedCommands(): Promise<number>;
}

/** How long a fence may stay unsignalled before its time is given up as unknown. */
const LONGEST_WAIT_MILLISECONDS = 1_000;

interface PendingFence {
  sync: WebGLSync;
  givenUpAt: number;
  resolve: (doneAt: number) => void;
}

/**
 * A watcher for `gl`. Without WebGL (the JavaScript renderer draws with the
 * CPU, synchronously), the commands are done when they return: `now()`.
 */
export function createGpuCompletionWatcher(gl: WebGL2RenderingContext | null, now: () => number): GpuCompletionWatcher {
  if (!gl) {
    return { afterQueuedCommands: () => Promise.resolve(now()) };
  }
  const pending: PendingFence[] = [];
  const channel = new MessageChannel();
  let pollScheduled = false;

  const schedulePoll = () => {
    if (!pollScheduled) {
      pollScheduled = true;
      channel.port2.postMessage(null);
    }
  };

  channel.port1.onmessage = () => {
    pollScheduled = false;
    const time = now();
    const contextLost = gl.isContextLost();
    for (let index = pending.length - 1; index >= 0; index -= 1) {
      const fence = pending[index];
      if (!fence) {
        continue;
      }
      const signalled = !contextLost && gl.getSyncParameter(fence.sync, gl.SYNC_STATUS) === gl.SIGNALED;
      if (signalled || contextLost || time > fence.givenUpAt) {
        pending.splice(index, 1);
        if (!contextLost) {
          gl.deleteSync(fence.sync);
        }
        fence.resolve(signalled ? time : Number.NaN);
      }
    }
    if (pending.length > 0) {
      schedulePoll();
    }
  };

  return {
    afterQueuedCommands(): Promise<number> {
      if (gl.isContextLost()) {
        return Promise.resolve(Number.NaN);
      }
      const sync = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0);
      if (!sync) {
        return Promise.resolve(Number.NaN);
      }
      // Sends the queued commands now rather than at the end of the task.
      gl.flush();
      return new Promise((resolve) => {
        pending.push({ sync, givenUpAt: now() + LONGEST_WAIT_MILLISECONDS, resolve });
        schedulePoll();
      });
    },
  };
}
