import { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { open } from '@tauri-apps/plugin-dialog';
import { LoaderCircle, Search, X } from 'lucide-react';
import type { GameExecutableCandidate } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { formatWindowsPath } from '@/shared/lib/windowsPath';
import { validateExecutable } from './executableGateway';
import {
  useGameExecutableDiscovery,
  type ExecutableDiscoveryController,
} from './useGameExecutableDiscovery';

interface GameExecutableFieldProps {
  gameType: number;
  value: string;
  onChange: (value: string, detected: boolean) => void;
  onCandidateSelected?: (candidate: GameExecutableCandidate) => void;
  xxmiRoots?: string[];
  disabled?: boolean;
  placeholder?: string;
  inputId?: string;
  discovery?: ExecutableDiscoveryController;
  showDetectButton?: boolean;
  hideResultsWhenValueSet?: boolean;
  compact?: boolean;
}

const CANDIDATE_PAGE_SIZE = 50;
const EMPTY_ROOTS: string[] = [];

export function GameExecutableField({
  gameType,
  value,
  onChange,
  onCandidateSelected,
  xxmiRoots,
  disabled = false,
  placeholder,
  inputId,
  discovery,
  showDetectButton = true,
  hideResultsWhenValueSet = false,
  compact = false,
}: GameExecutableFieldProps) {
  const { t } = useTranslation('settings');
  const generatedId = useId();
  const id = inputId ?? generatedId;
  const localDiscovery = useGameExecutableDiscovery(discovery ? EMPTY_ROOTS : xxmiRoots);
  const detector = discovery ?? localDiscovery;
  const [selectionError, setSelectionError] = useState<string | null>(null);
  const [isValidating, setIsValidating] = useState(false);
  const [dismissed, setDismissed] = useState(false);
  const [candidatePage, setCandidatePage] = useState(0);
  const revision = useRef(0);
  const rootsKey = JSON.stringify(xxmiRoots ?? []);

  useEffect(() => {
    revision.current += 1;
    setSelectionError(null);
    setIsValidating(false);
    setDismissed(false);
    setCandidatePage(0);
    return () => {
      revision.current += 1;
    };
  }, [gameType, rootsKey, disabled]);

  useEffect(() => {
    revision.current += 1;
    setIsValidating(false);
  }, [value]);

  const change = (path: string, detected: boolean) => {
    revision.current += 1;
    setIsValidating(false);
    setSelectionError(null);
    setDismissed(true);
    onChange(path, detected);
  };

  const browse = async () => {
    const request = ++revision.current;
    setIsValidating(false);
    setSelectionError(null);
    try {
      const selected = await open({
        directory: false,
        multiple: false,
        title: t('games.form.validation.pick_exe_title'),
        filters: [{ name: t('games.executable_detection.file_filter'), extensions: ['exe'] }],
      });
      if (request === revision.current && typeof selected === 'string') change(selected, false);
    } catch (error) {
      if (request === revision.current) setSelectionError(formatAppError(error));
    }
  };

  const select = async (path: string) => {
    const request = ++revision.current;
    setIsValidating(true);
    setSelectionError(null);
    try {
      const candidate = await validateExecutable({
        game_type: gameType,
        executable_path: path,
      });
      if (request === revision.current) {
        onCandidateSelected?.(candidate);
        change(candidate.executable_path, true);
      }
    } catch (error) {
      if (request === revision.current) setSelectionError(formatAppError(error));
    } finally {
      if (request === revision.current) setIsValidating(false);
    }
  };

  const scanning = detector.pendingTypes.includes(gameType);
  useEffect(() => {
    revision.current += 1;
    setIsValidating(false);
    if (scanning) {
      setDismissed(false);
      setCandidatePage(0);
    }
  }, [scanning]);
  const completed = detector.completedTypes.includes(gameType);
  const candidates = detector.candidates.filter((candidate) => candidate.game_type === gameType);
  const pageCount = Math.ceil(candidates.length / CANDIDATE_PAGE_SIZE);
  const page = Math.min(candidatePage, Math.max(0, pageCount - 1));
  const visibleCandidates = candidates.slice(
    page * CANDIDATE_PAGE_SIZE,
    (page + 1) * CANDIDATE_PAGE_SIZE,
  );
  const showResults = !dismissed && !scanning && !(hideResultsWhenValueSet && value.trim());
  const executable = formatWindowsPath(value);

  if (compact) {
    return (
      <div className="min-w-0 space-y-1.5" data-testid="game-executable-field">
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
          {executable && (
            <code
              className="min-w-0 flex-1 basis-32 truncate text-xs text-base-content/70"
              title={executable}
            >
              {executable}
            </code>
          )}
          {!executable && scanning && (
            <span role="status" className="flex items-center gap-1.5 text-xs text-base-content/65">
              <LoaderCircle
                className="size-3 animate-spin motion-reduce:animate-none"
                aria-hidden="true"
              />
              {t('games.executable_detection.checking')}
            </span>
          )}
          {(showResults || (!dismissed && !scanning && candidates.length > 1)) &&
            candidates.length > 0 && (
              <select
                className="select select-sm min-w-0 flex-1 basis-32"
                value=""
                aria-label={t('games.executable_detection.choose')}
                disabled={disabled || isValidating}
                onChange={(event) => {
                  if (event.target.value) void select(event.target.value);
                }}
              >
                <option value="" disabled>
                  {t('games.executable_detection.choose')}
                </option>
                {candidates.map((candidate) => (
                  <option key={candidate.executable_path} value={candidate.executable_path}>
                    {formatWindowsPath(candidate.executable_path)}
                  </option>
                ))}
              </select>
            )}
          {!scanning && (
            <button
              type="button"
              className="btn btn-ghost btn-xs"
              disabled={disabled || isValidating}
              onClick={() => void browse()}
            >
              {t(
                executable ? 'games.executable_detection.change' : 'games.executable_detection.add',
              )}
            </button>
          )}
          {executable && (
            <button
              type="button"
              className="btn btn-ghost btn-xs btn-square"
              aria-label={t('games.executable_detection.remove')}
              disabled={disabled}
              onClick={() => change('', false)}
            >
              <X className="size-3.5" aria-hidden="true" />
            </button>
          )}
        </div>
        {selectionError && (
          <p role="alert" className="text-xs text-error">
            {selectionError}
          </p>
        )}
        {!executable && !dismissed && detector.error && (
          <p role="status" className="text-xs text-base-content/65">
            {t('games.executable_detection.unavailable')}
          </p>
        )}
      </div>
    );
  }

  return (
    <div className="form-control min-w-0" data-testid="game-executable-field">
      <label className="label" htmlFor={id}>
        <span className="label-text font-medium">{t('games.form.exe_label')}</span>
      </label>
      <div className="flex flex-wrap items-center gap-2">
        <input
          id={id}
          name="game_exe"
          type="text"
          className="input input-bordered min-w-0 flex-1"
          value={executable}
          placeholder={placeholder ?? t('games.form.exe_placeholder')}
          disabled={disabled}
          aria-describedby={`${id}-help`}
          onChange={(event) => change(event.target.value, false)}
        />
        <button
          type="button"
          className="btn btn-neutral"
          disabled={disabled}
          onClick={() => void browse()}
        >
          {t('games.form.browse')}
        </button>
        {showDetectButton && (
          <button
            type="button"
            className="btn btn-outline"
            disabled={disabled || detector.pendingTypes.length > 0}
            onClick={() => {
              setDismissed(false);
              void detector.scan([gameType]);
            }}
          >
            {scanning ? (
              <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />
            ) : (
              <Search className="size-4" aria-hidden="true" />
            )}
            {t('games.executable_detection.detect')}
          </button>
        )}
      </div>
      <p id={`${id}-help`} className="mt-1 text-xs text-base-content/70">
        {t('games.form.exe_help')}
      </p>
      {scanning && (
        <div className="mt-2 flex items-center gap-2 text-sm" role="status">
          <span>{t('games.executable_detection.scanning')}</span>
          <button
            type="button"
            className="btn btn-ghost btn-xs"
            onClick={() => {
              setDismissed(true);
              detector.cancel();
            }}
          >
            {t('games.executable_detection.cancel')}
          </button>
        </div>
      )}
      {showResults && completed && candidates.length === 0 && (
        <p className="mt-2 text-sm" role="status">
          {t('games.executable_detection.empty')}
        </p>
      )}
      {showResults && candidates.length > 0 && (
        <fieldset className="mt-3 space-y-2">
          <legend className="text-sm font-medium">{t('games.executable_detection.results')}</legend>
          {visibleCandidates.map((candidate) => (
            <div
              key={candidate.executable_path}
              className="rounded-lg border border-base-300 p-3 space-y-2"
            >
              <p className="text-sm font-medium">
                {t(`games.executable_detection.games.${candidate.game_type}`)}
              </p>
              <code className="block break-all text-xs">
                {formatWindowsPath(candidate.executable_path)}
              </code>
              <p className="text-xs text-base-content/70">
                {candidate.sources
                  .map((source) => t(`games.executable_detection.sources.${source}`))
                  .join(', ')}
                {candidate.region && <span> · {candidate.region}</span>}
                {candidate.channel && <span> · {candidate.channel}</span>}
              </p>
              <button
                type="button"
                className="btn btn-primary btn-sm"
                disabled={disabled || isValidating}
                onClick={() => void select(candidate.executable_path)}
              >
                {t('games.executable_detection.use')}
              </button>
            </div>
          ))}
          {pageCount > 1 && (
            <div className="flex items-center gap-2">
              <button
                type="button"
                className="btn btn-ghost btn-sm"
                disabled={page === 0}
                onClick={() => setCandidatePage(page - 1)}
              >
                {t('games.executable_detection.previous')}
              </button>
              <span className="text-xs">
                {t('games.executable_detection.page', { current: page + 1, total: pageCount })}
              </span>
              <button
                type="button"
                className="btn btn-ghost btn-sm"
                disabled={page + 1 === pageCount}
                onClick={() => setCandidatePage(page + 1)}
              >
                {t('games.executable_detection.next')}
              </button>
            </div>
          )}
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            onClick={() => {
              revision.current += 1;
              setIsValidating(false);
              setDismissed(true);
            }}
          >
            {t('games.executable_detection.dismiss')}
          </button>
        </fieldset>
      )}
      {!dismissed && detector.issues.length > 0 && (
        <div className="mt-2 text-sm text-warning" role="status">
          <p>{t('games.executable_detection.partial')}</p>
          <ul className="mt-1 space-y-1">
            {detector.issues.map((issue, index) => (
              <li key={`${issue.source}:${issue.code}:${index}`}>
                {t('games.executable_detection.issue', {
                  source: t(`games.executable_detection.sources.${issue.source}`),
                  reason: t(`games.executable_detection.issues.${issue.code}`),
                })}
              </li>
            ))}
          </ul>
        </div>
      )}
      {(selectionError || (!dismissed && detector.error)) && (
        <p className="mt-2 text-sm text-error" role="alert">
          {selectionError || detector.error}
        </p>
      )}
    </div>
  );
}
