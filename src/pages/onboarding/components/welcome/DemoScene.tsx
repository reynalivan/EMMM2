import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Archive, ArrowDown, Check, FileCode, Folder, Layers, Minus, Plus } from 'lucide-react';

export type SceneId = 'classify' | 'organize' | 'toggle' | 'preset' | 'keyviewer';

const MOD = 'After Dark';
const ALTERNATIVE = 'Blue Hour';
const DESTINATION = 'Mods / Aster';
const FRAME =
  'mx-auto w-full max-w-md rounded-lg border border-base-content/10 bg-base-100 shadow-sm';

function Row({ Icon, name, detail }: { Icon: typeof Folder; name: ReactNode; detail?: ReactNode }) {
  return (
    <div className="flex min-h-8 items-center gap-2 px-2 py-1 text-xs">
      <Icon className="size-3.5 shrink-0 text-base-content/60" />
      <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">{name}</span>
      {detail}
    </div>
  );
}

function Swap({ before, after }: { before: ReactNode; after: ReactNode }) {
  return (
    <span className="grid min-w-0">
      <span data-demo-before className="col-start-1 row-start-1">
        {before}
      </span>
      <span data-demo-after className="col-start-1 row-start-1">
        {after}
      </span>
    </span>
  );
}

function Accent({ children }: { children: ReactNode }) {
  return <span className="font-medium text-primary">{children}</span>;
}

function PresetChange({
  current,
  proposed,
  result,
  direction,
}: {
  current: ReactNode;
  proposed: ReactNode;
  result: ReactNode;
  direction: 'enable' | 'disable';
}) {
  const Icon = direction === 'enable' ? Plus : Minus;
  return (
    <Swap
      before={
        <span className="grid">
          <span data-demo-current className="col-start-1 row-start-1 text-base-content/65">
            {current}
          </span>
          <span data-demo-cue className="col-start-1 row-start-1 flex items-center gap-1">
            <Icon className="size-3 shrink-0 text-primary" />
            <Accent>{proposed}</Accent>
          </span>
        </span>
      }
      after={result}
    />
  );
}

export function DemoScene({ scene }: { scene: SceneId }) {
  const { t } = useTranslation('welcome');
  const enabled = t('demo.enabled');
  const disabled = t('demo.disabled');

  switch (scene) {
    case 'classify':
      return (
        <div className={`${FRAME} space-y-1 p-2`}>
          <div data-demo-archive className="rounded-md bg-base-200/75">
            <Row
              Icon={Archive}
              name={`${MOD}.zip`}
              detail={
                <span className="grid place-items-center">
                  <span
                    data-demo-scan
                    className="col-start-1 row-start-1 h-1 w-10 rounded-full bg-base-content/15"
                  >
                    <span
                      data-demo-scan-fill
                      className="block h-full w-full origin-left rounded-full bg-primary"
                    />
                  </span>
                  <Check data-demo-cue className="col-start-1 row-start-1 size-3.5 text-primary" />
                </span>
              }
            />
          </div>
          <div className="flex h-7 items-center justify-center">
            <span
              data-demo-route
              className="grid size-6 place-items-center rounded-full bg-primary/10 text-primary"
            >
              <ArrowDown className="size-3.5" />
            </span>
          </div>
          <div className="relative rounded-md bg-base-200/75">
            <Target />
            <Row
              Icon={Folder}
              name={<span data-demo-cue>{DESTINATION}</span>}
              detail={
                <Swap
                  before={<span data-demo-cue>{t('demo.review_match')}</span>}
                  after={
                    <span
                      data-demo-imported
                      className="flex items-center gap-1 rounded bg-primary/10 px-1.5 py-0.5"
                    >
                      <Check className="size-3 shrink-0 text-primary" />
                      <Accent>{t('demo.import_confirmed')}</Accent>
                    </span>
                  }
                />
              }
            />
          </div>
        </div>
      );
    case 'organize':
      return (
        <div className={`${FRAME} p-2`}>
          <div className="relative">
            <div className="flex h-8 items-center gap-2 px-2 text-xs font-medium">
              <Folder className="size-3.5 text-base-content/60" /> {t('demo.unsorted_folder')}
            </div>
            <div className="ml-3 flex h-8 items-center gap-2 border-l border-base-content/15 pl-3 text-xs">
              <Folder data-demo-before className="size-3.5 text-base-content/60" />
              <span data-demo-before>{MOD}</span>
            </div>
            <div className="flex h-8 items-center gap-2 px-2 text-xs font-medium">
              <Folder className="size-3.5 text-primary" /> {t('demo.destination_folder')}
            </div>
            <div className="relative ml-3 flex h-8 items-center gap-2 rounded-r-md border-l border-base-content/15 pl-3 text-xs">
              <Target />
              <Folder data-demo-after className="size-3.5 text-primary" />
              <span data-demo-after>
                <Accent>{MOD}</Accent>
              </span>
            </div>
            <div
              data-demo-packet
              className="pointer-events-none absolute top-8 left-6 flex h-8 items-center gap-2 rounded-md bg-base-100 pr-2 text-xs font-medium text-primary opacity-0"
            >
              <Folder className="size-3.5 fill-primary/20" />
              {MOD}
            </div>
          </div>
        </div>
      );
    case 'toggle':
      return (
        <div className={`${FRAME} p-2`}>
          <div className="rounded-md bg-base-200/75">
            <Row
              Icon={Folder}
              name={MOD}
              detail={
                <span className="flex items-center gap-2">
                  <Swap before={<Accent>{enabled}</Accent>} after={disabled} />
                  <span
                    data-demo-toggle-control
                    className="relative h-4 w-7 shrink-0 rounded-full bg-base-content/15"
                  >
                    <span data-demo-before className="absolute inset-0 rounded-full bg-primary" />
                    <span
                      data-demo-switch
                      className="absolute top-0.5 left-0.5 size-3 rounded-full bg-base-content"
                    />
                  </span>
                </span>
              }
            />
          </div>
          <div className="relative mt-2 rounded-md border border-base-content/10 px-2 py-2 font-mono text-xs">
            <Target />
            <span className="text-base-content/60">{DESTINATION} / </span>
            <Swap
              before={MOD}
              after={
                <>
                  <span className="text-primary">{t('demo.disabled_prefix')}</span>
                  {MOD}
                </>
              }
            />
          </div>
        </div>
      );
    case 'preset':
      return (
        <div className={`${FRAME} overflow-hidden`}>
          <div className="flex items-center justify-between gap-2 border-b border-base-content/10 bg-base-200/75 px-3 py-2 text-xs">
            <span className="flex items-center gap-2 font-medium">
              <Layers className="size-3.5 text-primary" />{' '}
              {t('demo.preset_title', { name: ALTERNATIVE })}
            </span>
            <Swap
              before={<span data-demo-cue>{t('demo.review_changes')}</span>}
              after={<Accent>{t('demo.preset_active')}</Accent>}
            />
          </div>
          <div className="relative m-2 space-y-1 rounded-md">
            <Target />
            <div data-demo-diff="disable" className="rounded-md bg-base-200/70">
              <Row
                Icon={Folder}
                name={MOD}
                detail={
                  <PresetChange
                    current={enabled}
                    proposed={t('demo.will_disable')}
                    result={disabled}
                    direction="disable"
                  />
                }
              />
            </div>
            <div data-demo-diff="enable" className="rounded-md bg-base-200/70">
              <Row
                Icon={Folder}
                name={ALTERNATIVE}
                detail={
                  <PresetChange
                    current={disabled}
                    proposed={t('demo.will_enable')}
                    result={<Accent>{enabled}</Accent>}
                    direction="enable"
                  />
                }
              />
            </div>
          </div>
        </div>
      );
    case 'keyviewer':
      return (
        <div className={`${FRAME} overflow-hidden`}>
          <div className="relative grid min-h-24 grid-cols-[minmax(0,1fr)_auto] items-center gap-2 bg-base-200/70 p-2">
            <Target />
            <div className="relative grid min-h-20 place-items-center">
              <span className="absolute bottom-1 h-2 w-20 rounded-[50%] border border-base-content/10 bg-base-100/50" />
              <span
                data-demo-outfit-before
                className="col-start-1 row-start-1 text-base-content/60"
              >
                <Outfit variant="short" />
              </span>
              <span data-demo-outfit-after className="col-start-1 row-start-1 text-primary">
                <Outfit variant="coat" />
              </span>
            </div>
            <div
              data-demo-after
              data-demo-overlay
              className="self-start rounded-md border border-base-content/10 bg-base-100 px-2 py-1.5 text-xs"
            >
              <div className="mb-1 flex items-center gap-1 font-medium">
                <FileCode className="size-3 text-primary" /> {t('demo.keyviewer_title')}
              </div>
              <span className="flex flex-wrap items-center gap-x-1.5 border-t border-base-content/10 pt-1">
                <kbd className="rounded border border-primary/25 bg-primary/10 px-1 font-mono text-primary">
                  {t('demo.key_f6')}
                </kbd>
                {t('demo.cycle_outfit')}
              </span>
            </div>
          </div>
          <div className="flex items-center justify-between gap-2 border-t border-base-content/10 px-3 py-1.5 text-xs">
            <span className="text-base-content/65">{t('demo.game_preview')}</span>
            <div className="flex gap-1.5">
              {[
                { action: 'outfit', key: 'F6' },
                { action: 'overlay', key: 'F7' },
              ].map(({ action, key }) => (
                <kbd
                  key={key}
                  data-demo-key={action}
                  className="relative grid min-w-7 place-items-center rounded border border-base-content/15 px-1.5 py-0.5 font-mono"
                >
                  <span
                    data-demo-key-light
                    className="absolute inset-0 rounded bg-primary/25 opacity-0"
                  />
                  <span className="relative">{key}</span>
                </kbd>
              ))}
            </div>
          </div>
        </div>
      );
  }
}

function Outfit({ variant }: { variant: 'short' | 'coat' }) {
  const coat = variant === 'coat';
  return (
    <svg aria-hidden="true" viewBox="0 0 64 84" className="relative h-20 w-16" fill="none">
      <g stroke="currentColor" strokeWidth="1.5" strokeLinejoin="round" strokeLinecap="round">
        <circle cx="32" cy="10" r="5" fill="currentColor" fillOpacity=".16" />
        <path d="M27 54v23h-5m15-23v23h5" />
        <path
          d={
            coat
              ? 'M24 20l-9 5-5 20 7 2 5-15-2 30h24l-2-30 5 15 7-2-5-20-9-5-8 7z'
              : 'M25 20l-10 5-6 13 8 4 5-8v19h20V34l5 8 8-4-6-13-10-5-7 6z'
          }
          fill="currentColor"
          fillOpacity={coat ? '.24' : '.1'}
        />
        {coat ? (
          <path d="M24 20l8 16 8-16m-8 16v26m-8-15h4m8 0h4" />
        ) : (
          <path d="M22 45h20m-10-19v14" />
        )}
      </g>
    </svg>
  );
}

function Target() {
  return (
    <span
      data-demo-target
      className="pointer-events-none absolute inset-0 rounded-[inherit] ring-1 ring-primary/45 opacity-0"
    />
  );
}
