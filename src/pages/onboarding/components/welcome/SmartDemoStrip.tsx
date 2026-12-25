import { useCallback, useLayoutEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useAnimate, type AnimationSequence } from 'motion/react';
import { Pause, Play } from 'lucide-react';
import { usePrefersReducedMotion } from '../../../../shared/lib/hooks/usePrefersReducedMotion';
import { DemoScene, type SceneId } from './DemoScene';

const SCENES = [
  { id: 'classify', cueAt: 1.1, changeAt: 2.55, duration: 4.4 },
  { id: 'organize', changeAt: 1.25, duration: 3.4 },
  { id: 'toggle', changeAt: 0.65, duration: 4 },
  { id: 'preset', cueAt: 0.9, changeAt: 2.35, duration: 4.2 },
  { id: 'keyviewer', changeAt: 2.25, duration: 4.3 },
] as const satisfies readonly {
  id: SceneId;
  cueAt?: number;
  changeAt: number;
  duration: number;
}[];

const EASE_OUT = [0.22, 1, 0.36, 1] as const;
const EASE_IN_OUT = [0.45, 0, 0.25, 1] as const;
const ENTER_DURATION = 0.46;
const CHANGE_DURATION = 0.38;
const EXIT_DURATION = 0.16;
const HANDOFF_DURATION = 0.36;
const HEADING_SWAP_DELAY = 0.16;
const TRANSFER_DURATION = 0.72;
const RESTORE_AT = 2.25;
const OUTFIT_AT = 0.95;
const KEY_PRESS_DURATION = 0.38;

const PLAYING_STYLES =
  '[&_[data-demo-after]]:opacity-0 [&_[data-demo-archive]]:opacity-0 [&_[data-demo-cue]]:opacity-0 [&_[data-demo-outfit-after]]:opacity-0 [&_[data-demo-route]]:opacity-0 [&_[data-demo-scan-fill]]:[transform:scaleX(0)] [&_[data-demo-switch]]:[transform:translateX(12px)]';

function settledStyles(scene: SceneId) {
  return scene === 'toggle'
    ? '[&_[data-demo-after]]:opacity-0 [&_[data-demo-switch]]:[transform:translateX(12px)]'
    : '[&_[data-demo-before]]:opacity-0 [&_[data-demo-outfit-before]]:opacity-0 [&_[data-demo-scan]]:opacity-0';
}

function DemoStage({
  scene,
  previousScene,
  playing,
  paused,
  onFinish,
}: {
  scene: (typeof SCENES)[number];
  previousScene: SceneId | null;
  playing: boolean;
  paused: boolean;
  onFinish: (sceneId: SceneId) => void;
}) {
  const { t } = useTranslation('welcome');
  const [scope, animateScene] = useAnimate<HTMLDivElement>();
  const outgoingRef = useRef<HTMLDivElement>(null);
  const playbackRef = useRef<ReturnType<typeof animateScene> | null>(null);

  useLayoutEffect(() => {
    if (!playing) return;

    const transfersFolder = scene.id === 'organize';
    const revealAt = scene.changeAt + (transfersFolder ? TRANSFER_DURATION : EXIT_DURATION);
    const sequence: AnimationSequence = [
      [
        scope.current,
        { opacity: [0, 1], y: [8, 0], scale: [0.988, 1], filter: ['blur(3px)', 'blur(0px)'] },
        { at: 0, duration: ENTER_DURATION },
      ],
      ['[data-demo-before]', { opacity: [1, 0] }, { at: scene.changeAt, duration: EXIT_DURATION }],
      [
        '[data-demo-after]',
        { opacity: [0, 1], y: [4, 0] },
        { at: revealAt, duration: CHANGE_DURATION },
      ],
      [
        '[data-demo-target]',
        { opacity: [0, 1, 0] },
        { at: revealAt - 0.1, duration: 0.65, times: [0, 0.3, 1] },
      ],
      [
        scope.current,
        { opacity: [1, 1] },
        { at: ENTER_DURATION, duration: scene.duration - ENTER_DURATION },
      ],
    ];

    if (outgoingRef.current) {
      sequence.push([
        outgoingRef.current,
        { opacity: [1, 0], y: [0, -7], scale: [1, 0.988], filter: ['blur(0px)', 'blur(3px)'] },
        { at: 0, duration: HANDOFF_DURATION, ease: EASE_IN_OUT },
      ]);
      const outgoingHeading = outgoingRef.current.querySelector('h2');
      if (outgoingHeading) {
        sequence.push([
          outgoingHeading,
          { opacity: [1, 0] },
          { at: 0, duration: HEADING_SWAP_DELAY },
        ]);
      }
      sequence.push([
        '[data-demo-heading]',
        { opacity: [0, 1], y: [3, 0] },
        { at: HEADING_SWAP_DELAY, duration: CHANGE_DURATION },
      ]);
    }

    if ('cueAt' in scene) {
      sequence.push([
        '[data-demo-cue]',
        { opacity: [0, 1] },
        { at: scene.cueAt, duration: CHANGE_DURATION },
      ]);
    }

    if (scene.id === 'classify') {
      sequence.push([
        '[data-demo-archive]',
        { opacity: [0, 1], x: [-18, 0], y: [-10, 0] },
        { at: 0.06, duration: ENTER_DURATION },
      ]);
      sequence.push(
        ['[data-demo-scan-fill]', { scaleX: [0, 1] }, { at: 0.3, duration: 0.76 }],
        ['[data-demo-scan]', { opacity: [1, 0] }, { at: scene.cueAt, duration: EXIT_DURATION }],
        [
          '[data-demo-route]',
          { opacity: [0, 1], y: [-6, 0], scale: [0.85, 1] },
          { at: scene.cueAt - 0.08, duration: CHANGE_DURATION },
        ],
        ['[data-demo-imported]', { scale: [0.85, 1] }, { at: revealAt, duration: CHANGE_DURATION }],
      );
    }

    if (transfersFolder) {
      sequence.push([
        '[data-demo-packet]',
        { x: [0, 24, 0], y: [0, 64], scale: [1, 1.035, 1], opacity: [0, 1, 1, 0] },
        {
          at: scene.changeAt,
          duration: TRANSFER_DURATION,
          ease: EASE_IN_OUT,
          opacity: { times: [0, 0.14, 0.9, 1] },
        },
      ]);
    }

    if (scene.id === 'toggle') {
      sequence.push(
        [
          '[data-demo-toggle-control]',
          { scale: [1, 0.9, 1] },
          { at: scene.changeAt - 0.12, duration: 0.28 },
        ],
        [
          '[data-demo-switch]',
          { transform: ['translateX(12px)', 'translateX(0px)'] },
          { at: scene.changeAt, duration: CHANGE_DURATION, ease: EASE_IN_OUT },
        ],
        ['[data-demo-after]', { opacity: [1, 0] }, { at: RESTORE_AT, duration: EXIT_DURATION }],
        [
          '[data-demo-before]',
          { opacity: [0, 1] },
          { at: RESTORE_AT + EXIT_DURATION, duration: CHANGE_DURATION },
        ],
        [
          '[data-demo-switch]',
          { transform: ['translateX(0px)', 'translateX(12px)'] },
          { at: RESTORE_AT, duration: CHANGE_DURATION, ease: EASE_IN_OUT },
        ],
        [
          '[data-demo-toggle-control]',
          { scale: [1, 0.9, 1] },
          { at: RESTORE_AT - 0.12, duration: 0.28 },
        ],
      );
    }

    if (scene.id === 'preset') {
      sequence.push(
        [
          '[data-demo-current]',
          { opacity: [1, 0] },
          { at: scene.cueAt - EXIT_DURATION, duration: EXIT_DURATION },
        ],
        ['[data-demo-diff="disable"]', { x: [0, -5, 0] }, { at: scene.cueAt, duration: 0.42 }],
        ['[data-demo-diff="enable"]', { x: [0, 5, 0] }, { at: scene.cueAt + 0.1, duration: 0.42 }],
      );
    }

    if (scene.id === 'keyviewer') {
      const outfitKeyAt = OUTFIT_AT - 0.18;
      const overlayKeyAt = scene.changeAt - 0.22;
      sequence.push(
        [
          '[data-demo-key="outfit"]',
          { scale: [1, 0.87, 1] },
          { at: outfitKeyAt, duration: KEY_PRESS_DURATION },
        ],
        [
          '[data-demo-key="outfit"] [data-demo-key-light]',
          { opacity: [0, 1, 0] },
          { at: outfitKeyAt, duration: KEY_PRESS_DURATION },
        ],
        [
          '[data-demo-overlay]',
          { x: [18, 0], scale: [0.94, 1] },
          { at: revealAt, duration: CHANGE_DURATION },
        ],
        [
          '[data-demo-outfit-before]',
          { opacity: [1, 0], scale: [1, 0.92] },
          { at: OUTFIT_AT, duration: EXIT_DURATION },
        ],
        [
          '[data-demo-outfit-after]',
          { opacity: [0, 1], y: [5, 0], scale: [0.92, 1] },
          { at: OUTFIT_AT + EXIT_DURATION, duration: CHANGE_DURATION },
        ],
        [
          '[data-demo-key="overlay"]',
          { scale: [1, 0.87, 1] },
          { at: overlayKeyAt, duration: KEY_PRESS_DURATION },
        ],
        [
          '[data-demo-key="overlay"] [data-demo-key-light]',
          { opacity: [0, 1, 0] },
          { at: overlayKeyAt, duration: KEY_PRESS_DURATION },
        ],
      );
    }

    const playback = animateScene(sequence, { defaultTransition: { ease: EASE_OUT } });
    playbackRef.current = playback;
    let active = true;
    void playback.then(() => {
      if (active) onFinish(scene.id);
    });
    return () => {
      active = false;
      playback.cancel();
      playbackRef.current = null;
    };
  }, [animateScene, onFinish, playing, previousScene, scene, scope]);

  useLayoutEffect(() => {
    const playback = playbackRef.current;
    if (paused) playback?.pause();
    else if (playback?.state === 'paused') playback.play();
  }, [paused, playing, scene]);

  return (
    <div className="relative isolate">
      {playing && previousScene && (
        <div
          ref={outgoingRef}
          aria-hidden="true"
          className={`pointer-events-none absolute inset-x-0 top-0 ${settledStyles(previousScene)}`}
        >
          <SceneHeading title={t(`demo.${previousScene}.title`)} />
          <DemoScene scene={previousScene} />
        </div>
      )}
      <div
        ref={scope}
        className={
          playing
            ? `${PLAYING_STYLES} ${previousScene ? '[&_[data-demo-heading]]:opacity-0' : ''}`
            : settledStyles(scene.id)
        }
      >
        <SceneHeading title={t(`demo.${scene.id}.title`)} />
        <p className="sr-only">{t(`demo.${scene.id}.description`)}</p>
        <div aria-hidden="true">
          <DemoScene scene={scene.id} />
        </div>
      </div>
    </div>
  );
}

function SceneHeading({ title }: { title: string }) {
  return (
    <h2
      data-demo-heading
      className="mx-auto mb-3 w-full max-w-md px-9 text-center text-sm font-medium text-base-content"
    >
      {title}
    </h2>
  );
}

export default function SmartDemoStrip() {
  const { t } = useTranslation('welcome');
  const [position, setPosition] = useState<{ active: number; previous: SceneId | null }>({
    active: 0,
    previous: null,
  });
  const [paused, setPaused] = useState(false);
  const prefersReducedMotion = usePrefersReducedMotion();

  const finishScene = useCallback((sceneId: SceneId) => {
    setPosition((current) =>
      SCENES[current.active].id === sceneId
        ? { active: (current.active + 1) % SCENES.length, previous: sceneId }
        : current,
    );
  }, []);

  const PlaybackIcon = paused ? Play : Pause;

  return (
    <section
      className="relative mx-auto w-full max-w-3xl overflow-hidden rounded-xl border border-base-content/10 bg-base-200/50 text-left"
      aria-label={t('demo.aria_label')}
    >
      <div className="grid">
        {SCENES.map((scene, index) => {
          const active = index === position.active;
          const playing = active && !prefersReducedMotion;
          return (
            <div
              key={scene.id}
              aria-hidden={!active}
              className={`col-start-1 row-start-1 min-w-0 p-4 sm:px-5 ${active ? '' : 'invisible'}`}
            >
              <DemoStage
                key={playing ? 'playing' : 'idle'}
                scene={scene}
                previousScene={playing ? position.previous : null}
                playing={playing}
                paused={paused}
                onFinish={finishScene}
              />
            </div>
          );
        })}
      </div>
      {!prefersReducedMotion && (
        <>
          <div aria-hidden="true" className="flex items-center justify-center gap-1.5 pb-3 pt-0.5">
            {SCENES.map((scene, index) => {
              const active = index === position.active;
              return (
                <button
                  key={scene.id}
                  type="button"
                  tabIndex={-1}
                  onClick={() =>
                    setPosition((current) => ({
                      active: index,
                      previous: SCENES[current.active].id,
                    }))
                  }
                  className={`h-1.5 rounded-full transition-all duration-300 ease-out ${
                    active ? 'w-5 bg-primary' : 'w-1.5 bg-base-content/20 hover:bg-base-content/40'
                  }`}
                />
              );
            })}
          </div>
          <button
            type="button"
            onClick={() => setPaused((current) => !current)}
            aria-label={t(paused ? 'demo.resume' : 'demo.pause')}
            className="absolute top-2 right-2 grid size-9 place-items-center rounded-md text-base-content/60 hover:bg-base-content/5 hover:text-base-content focus-visible:outline-2 focus-visible:outline-primary"
          >
            <PlaybackIcon aria-hidden="true" className="size-4" />
          </button>
        </>
      )}
    </section>
  );
}
