import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { negotiateWebmMimeType, recordCanvasShowcaseWebm } from './showcaseRecorder';

describe('showcaseRecorder (WebM codec negotiation & canvas capture)', () => {
  const originalMediaRecorder = globalThis.MediaRecorder;
  const originalRaf = globalThis.requestAnimationFrame;
  const originalCancelRaf = globalThis.cancelAnimationFrame;
  let rafQueue: FrameRequestCallback[] = [];
  let nowValue = 0;

  beforeEach(() => {
    rafQueue = [];
    nowValue = 0;
    vi.spyOn(performance, 'now').mockImplementation(() => nowValue);
    globalThis.requestAnimationFrame = vi.fn((cb: FrameRequestCallback) => {
      rafQueue.push(cb);
      return rafQueue.length;
    });
    globalThis.cancelAnimationFrame = vi.fn();
  });

  afterEach(() => {
    globalThis.MediaRecorder = originalMediaRecorder;
    globalThis.requestAnimationFrame = originalRaf;
    globalThis.cancelAnimationFrame = originalCancelRaf;
    vi.restoreAllMocks();
  });

  it('negotiates vp9 > vp8 > webm and returns null when unsupported', () => {
    expect(negotiateWebmMimeType((m) => m === 'video/webm;codecs=vp9' || m === 'video/webm')).toBe(
      'video/webm;codecs=vp9',
    );
    expect(negotiateWebmMimeType((m) => m === 'video/webm;codecs=vp8' || m === 'video/webm')).toBe(
      'video/webm;codecs=vp8',
    );
    expect(negotiateWebmMimeType((m) => m === 'video/webm')).toBe('video/webm');
    expect(negotiateWebmMimeType(() => false)).toBeNull();
  });

  it('records frames, returns WebM bytes, and stops tracks cleanly', async () => {
    const trackStop = vi.fn();
    const fakeStream = {
      getTracks: () => [{ stop: trackStop }],
    } as unknown as MediaStream;

    const fakeCanvas = document.createElement('canvas') as HTMLCanvasElement & {
      captureStream?: (fps?: number) => MediaStream;
    };
    fakeCanvas.captureStream = vi.fn(() => fakeStream);

    class FakeMediaRecorder {
      static isTypeSupported = (m: string) => m === 'video/webm;codecs=vp9';
      state: RecordingState = 'inactive';
      ondataavailable: ((e: BlobEvent) => void) | null = null;
      onstop: (() => void) | null = null;
      onerror: ((e: Event) => void) | null = null;
      start(): void {
        this.state = 'recording';
      }
      stop(): void {
        this.state = 'inactive';
        const chunk = new Blob([new Uint8Array([0x1a, 0x45, 0xdf, 0xa3])], {
          type: 'video/webm;codecs=vp9',
        });
        this.ondataavailable?.({ data: chunk } as BlobEvent);
        this.onstop?.();
      }
    }
    globalThis.MediaRecorder = FakeMediaRecorder as unknown as typeof MediaRecorder;

    const driveFrame = vi.fn();
    const onProgress = vi.fn();
    const promise = recordCanvasShowcaseWebm({
      canvas: fakeCanvas,
      durationMs: 1000,
      fps: 30,
      driveFrame,
      onProgress,
    });

    // Advance two frames to reach 100%.
    nowValue = 500;
    rafQueue.shift()?.(500);
    nowValue = 1000;
    rafQueue.shift()?.(1000);

    const bytes = await promise;
    expect(Array.from(bytes)).toEqual([0x1a, 0x45, 0xdf, 0xa3]);
    expect(driveFrame).toHaveBeenCalledWith(0, 0);
    expect(driveFrame).toHaveBeenCalledWith(0.5, 0.5);
    expect(driveFrame).toHaveBeenCalledWith(1, 1);
    expect(onProgress).toHaveBeenLastCalledWith(1);
    expect(trackStop).toHaveBeenCalledTimes(1);
  });

  it('aborts cleanly via AbortSignal and releases tracks', async () => {
    const trackStop = vi.fn();
    const fakeStream = {
      getTracks: () => [{ stop: trackStop }],
    } as unknown as MediaStream;

    const fakeCanvas = document.createElement('canvas') as HTMLCanvasElement & {
      captureStream?: (fps?: number) => MediaStream;
    };
    fakeCanvas.captureStream = vi.fn(() => fakeStream);

    class FakeMediaRecorder {
      static isTypeSupported = () => true;
      state: RecordingState = 'inactive';
      ondataavailable: ((e: BlobEvent) => void) | null = null;
      onstop: (() => void) | null = null;
      onerror: ((e: Event) => void) | null = null;
      start(): void {
        this.state = 'recording';
      }
      stop(): void {
        this.state = 'inactive';
        this.onstop?.();
      }
    }
    globalThis.MediaRecorder = FakeMediaRecorder as unknown as typeof MediaRecorder;

    const controller = new AbortController();
    const promise = recordCanvasShowcaseWebm({
      canvas: fakeCanvas,
      durationMs: 3000,
      fps: 30,
      driveFrame: vi.fn(),
      signal: controller.signal,
    });

    controller.abort();
    await expect(promise).rejects.toMatchObject({ name: 'AbortError' });
    expect(trackStop).toHaveBeenCalled();
    expect(globalThis.cancelAnimationFrame).toHaveBeenCalled();
  });

  it('rejects with an actionable message when MediaRecorder or captureStream is unavailable', async () => {
    const canvas = document.createElement('canvas');
    // Missing captureStream
    await expect(
      recordCanvasShowcaseWebm({
        canvas,
        durationMs: 1000,
        fps: 30,
        driveFrame: vi.fn(),
      }),
    ).rejects.toThrow(/MediaRecorder|captureStream/i);
  });
});
