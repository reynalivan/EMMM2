import { useEffect, useMemo, useRef, useState } from 'react';
import type { AppSettings } from '@/entities/settings';
import { formatAppError } from '@/shared/lib/appError';
import { logger } from '@/shared/lib/logger';
import { toast } from '@/shared/ui/toast';
import { normalizeBlacklistList } from '../utils/recentSecondarySort';

const BLOCKED_AUTHORS_STORAGE_KEY = 'emmm:discover:blocked_authors';
const BLOCKED_KEYWORDS_STORAGE_KEY = 'emmm:discover:blocked_keywords';
const BLACKLIST_MIGRATED_KEY = 'emmm:discover:blacklist_migrated_v1';

function readStoredString(key: string): string {
  try {
    return window.localStorage.getItem(key) ?? '';
  } catch {
    return '';
  }
}

interface UseDiscoverBlacklistOptions {
  settings: AppSettings | undefined;
  saveSettingsAsync: (next: AppSettings) => Promise<unknown>;
}

export function useDiscoverBlacklist({ settings, saveSettingsAsync }: UseDiscoverBlacklistOptions) {
  const [blockedAuthorsInput, setBlockedAuthorsInput] = useState<string>(() =>
    readStoredString(BLOCKED_AUTHORS_STORAGE_KEY),
  );
  const [blockedKeywordsInput, setBlockedKeywordsInput] = useState<string>(() =>
    readStoredString(BLOCKED_KEYWORDS_STORAGE_KEY),
  );
  const blacklistHydratedRef = useRef(false);
  const blacklistSaveTimerRef = useRef<number | null>(null);
  const settingsRef = useRef(settings);

  useEffect(() => {
    settingsRef.current = settings;
  }, [settings]);

  useEffect(() => {
    if (!settings || blacklistHydratedRef.current) return;
    blacklistHydratedRef.current = true;
    const remoteAuthors = settings.discover_blacklist?.blocked_authors ?? [];
    const remoteKeywords = settings.discover_blacklist?.blocked_keywords ?? [];
    const hasRemote = remoteAuthors.length > 0 || remoteKeywords.length > 0;
    const migrated = (() => {
      try {
        return window.localStorage.getItem(BLACKLIST_MIGRATED_KEY) === '1';
      } catch {
        return true;
      }
    })();

    if (hasRemote || migrated) {
      setBlockedAuthorsInput(remoteAuthors.join(', '));
      setBlockedKeywordsInput(remoteKeywords.join(', '));
      return;
    }

    const legacyAuthors = normalizeBlacklistList(readStoredString(BLOCKED_AUTHORS_STORAGE_KEY));
    const legacyKeywords = normalizeBlacklistList(readStoredString(BLOCKED_KEYWORDS_STORAGE_KEY));
    if (legacyAuthors.length === 0 && legacyKeywords.length === 0) {
      try {
        window.localStorage.setItem(BLACKLIST_MIGRATED_KEY, '1');
      } catch {
        // Ignore storage access errors.
      }
      return;
    }
    setBlockedAuthorsInput(legacyAuthors.join(', '));
    setBlockedKeywordsInput(legacyKeywords.join(', '));
    void saveSettingsAsync({
      ...settings,
      discover_blacklist: {
        blocked_authors: legacyAuthors,
        blocked_keywords: legacyKeywords,
      },
    })
      .then(() => {
        try {
          window.localStorage.setItem(BLACKLIST_MIGRATED_KEY, '1');
        } catch {
          // Ignore storage access errors.
        }
      })
      .catch((err) => {
        void logger.warn(`Failed to migrate discover blacklist: ${formatAppError(err)}`);
      });
  }, [settings, saveSettingsAsync]);

  const scheduleBlacklistSave = (nextAuthorsRaw: string, nextKeywordsRaw: string) => {
    if (!settingsRef.current) return;
    if (blacklistSaveTimerRef.current !== null) {
      window.clearTimeout(blacklistSaveTimerRef.current);
    }
    blacklistSaveTimerRef.current = window.setTimeout(() => {
      blacklistSaveTimerRef.current = null;
      const latest = settingsRef.current;
      if (!latest) return;
      void saveSettingsAsync({
        ...latest,
        discover_blacklist: {
          blocked_authors: normalizeBlacklistList(nextAuthorsRaw),
          blocked_keywords: normalizeBlacklistList(nextKeywordsRaw),
        },
      }).catch((err) => {
        toast.error(formatAppError(err));
      });
    }, 400);
  };

  useEffect(
    () => () => {
      if (blacklistSaveTimerRef.current !== null) {
        window.clearTimeout(blacklistSaveTimerRef.current);
      }
    },
    [],
  );

  const blockedAuthors = useMemo(
    () => normalizeBlacklistList(blockedAuthorsInput),
    [blockedAuthorsInput],
  );
  const blockedKeywords = useMemo(
    () => normalizeBlacklistList(blockedKeywordsInput),
    [blockedKeywordsInput],
  );

  return {
    blockedAuthorsInput,
    setBlockedAuthorsInput,
    blockedKeywordsInput,
    setBlockedKeywordsInput,
    blockedAuthors,
    blockedKeywords,
    blacklistRuleCount: blockedAuthors.length + blockedKeywords.length,
    scheduleBlacklistSave,
  };
}
