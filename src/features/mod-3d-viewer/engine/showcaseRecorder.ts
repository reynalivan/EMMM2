const WEBM_MIME_CANDIDATES = [
  'video/webm;codecs=vp9',
  'video/webm;codecs=vp8',
  'video/webm',
] as const;

export interface ShowcaseRecorderOptions {
  canvas: HTMLCanvasElement;
  durationMs: number;
  fps: number;
  driveFrame: (progress: number, elapsedSec: number) => void;
  onProgress?: (progress: number) => void;
  signal?: AbortSignal;
  mimeType?: string;
  videoBitsPerSecond?: number;
}

function createAbortError(message = 'Showcase recording cancelled.'): Error {
  const err = new Error(message);
  err.name = 'AbortError';
  return err;
}

/**
 * Selects the best supported WebM MIME profile (`vp9` → `vp8` → `webm`).
 * Returns `null` when `MediaRecorder` or WebM encoding is unavailable.
 */
export function negotiateWebmMimeType(isTypeSupported?: (mime: string) => boolean): string | null {
  const probe =
    isTypeSupported ??
    (typeof MediaRecorder !== 'undefined' && typeof MediaRecorder.isTypeSupported === 'function'
      ? (mime: string) => MediaRecorder.isTypeSupported(mime)
      : null);
  if (!probe) return null;

  for (const candidate of WEBM_MIME_CANDIDATES) {
    if (probe(candidate)) {
      return candidate;
    }
  }
  return null;
}

/**
 * Records a clean canvas animation sweep (`turntable` or `head_turn`) to WebM bytes using
 * `canvas.captureStream(fps)` + `MediaRecorder`. Always stops tracks and timers on exit/abort.
 */
export async function recordCanvasShowcaseWebm(
  options: ShowcaseRecorderOptions,
): Promise<Uint8Array> {
  const { canvas, durationMs, fps, driveFrame, onProgress, signal } = options;
  if (signal?.aborted) {
    throw createAbortError();
  }
  if (!Number.isFinite(durationMs) || durationMs <= 0) {
    throw new Error(`Invalid showcase recording duration: ${durationMs}ms.`);
  }
  if (!Number.isFinite(fps) || fps <= 0) {
    throw new Error(`Invalid showcase recording fps: ${fps}.`);
  }
  if (typeof MediaRecorder === 'undefined') {
    throw new Error('MediaRecorder is not available in this WebView environment.');
  }
  const captureStream = (
    canvas as HTMLCanvasElement & {
      captureStream?: (frameRate?: number) => MediaStream;
    }
  ).captureStream;
  if (typeof captureStream !== 'function') {
    throw new Error('HTMLCanvasElement.captureStream is not supported in this environment.');
  }

  const mimeType = options.mimeType ?? negotiateWebmMimeType();
  if (!mimeType) {
    throw new Error('No supported WebM video codec (vp9/vp8/webm) found in MediaRecorder.');
  }

  const stream = captureStream.call(canvas, fps);
  const recorderOptions: MediaRecorderOptions = { mimeType };
  if (options.videoBitsPerSecond !== undefined) {
    recorderOptions.videoBitsPerSecond = options.videoBitsPerSecond;
  }

  let recorder: MediaRecorder | null = null;
  let rafId: number | null = null;
  let aborted = false;

  const stopTracks = (): void => {
    if (typeof stream.getTracks === 'function') {
      for (const track of stream.getTracks()) {
        track.stop();
      }
    }
  };

  try {
    recorder = new MediaRecorder(stream, recorderOptions);
    const chunks: Blob[] = [];

    const finishedBytes = new Promise<Uint8Array>((resolve, reject) => {
      const activeRecorder = recorder!;

      const cleanup = (): void => {
        if (rafId !== null) {
          cancelAnimationFrame(rafId);
          rafId = null;
        }
        signal?.removeEventListener('abort', handleAbort);
        stopTracks();
      };

      const stopRecorderSafely = (): void => {
        if (activeRecorder.state !== 'inactive') {
          activeRecorder.stop();
        }
      };

      const handleAbort = (): void => {
        aborted = true;
        stopRecorderSafely();
        cleanup();
        reject(createAbortError());
      };

      signal?.addEventListener('abort', handleAbort, { once: true });

      activeRecorder.ondataavailable = (event: BlobEvent) => {
        if (event.data && event.data.size > 0) {
          chunks.push(event.data);
        }
      };

      activeRecorder.onerror = (event: Event) => {
        cleanup();
        const detail =
          'error' in event && event.error instanceof Error
            ? event.error.message
            : 'Recording error';
        reject(new Error(`Showcase recording failed: ${detail}`));
      };

      activeRecorder.onstop = () => {
        cleanup();
        if (aborted) return;
        const blob = new Blob(chunks, { type: mimeType });
        blob
          .arrayBuffer()
          .then((buf) => resolve(new Uint8Array(buf)))
          .catch((err) => reject(err instanceof Error ? err : new Error(String(err))));
      };

      const startMs = performance.now();
      driveFrame(0, 0);
      onProgress?.(0);
      activeRecorder.start();

      const tick = (): void => {
        if (aborted || activeRecorder.state === 'inactive') return;
        const elapsedMs = Math.max(0, performance.now() - startMs);
        const progress = Math.min(1, elapsedMs / durationMs);
        driveFrame(progress, elapsedMs / 1000);
        onProgress?.(progress);
        if (progress >= 1) {
          stopRecorderSafely();
          return;
        }
        rafId = requestAnimationFrame(tick);
      };

      rafId = requestAnimationFrame(tick);
    });

    return await finishedBytes;
  } catch (err) {
    if (rafId !== null) {
      cancelAnimationFrame(rafId);
      rafId = null;
    }
    if (recorder && recorder.state !== 'inactive') {
      recorder.stop();
    }
    stopTracks();
    throw err;
  }
}
