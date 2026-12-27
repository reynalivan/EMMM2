import i18n, { type BackendModule } from 'i18next';
import { initReactI18next } from 'react-i18next';
import LanguageDetector from 'i18next-browser-languagedetector';

export const namespaces = [
  'common',
  'welcome',
  'onboarding',
  'layout',
  'dashboard',
  'grid',
  'objects',
  'browser',
  'discover',
  'scanner',
  'collections',
  'settings',
  'folder_grid',
  'preview',
  'match_wizard',
  'mod_inbox',
  'history',
] as const;

const BOOT_NAMESPACES = ['common', 'layout', 'dashboard', 'welcome', 'onboarding'] as const;

type DynamicLocale = 'id' | 'zh' | 'ko' | 'ja';
const DYNAMIC_LOCALES = new Set<string>(['id', 'zh', 'ko', 'ja']);

// Only eager-bundle the 5 cold-start namespaces; all remaining EN/locale JSONs
// load on demand so they stay out of the critical startup bundle.
const EN_BOOT_MODULES = import.meta.glob<{ default: Record<string, unknown> }>(
  '../../shared/i18n/locales/en/{common,layout,dashboard,welcome,onboarding}.json',
  { eager: true },
);

const LAZY_LOCALE_MODULES = import.meta.glob<{ default: Record<string, unknown> }>(
  '../../shared/i18n/locales/{en,id,zh,ko,ja}/*.json',
);

function parseLocaleKey(path: string): { locale: string; ns: string } | null {
  const match = path.match(/locales\/([^/]+)\/([^/]+)\.json$/);
  return match ? { locale: match[1]!, ns: match[2]! } : null;
}

const lazyLoaders = new Map<string, () => Promise<{ default: Record<string, unknown> }>>();
for (const [path, loader] of Object.entries(LAZY_LOCALE_MODULES)) {
  const parsed = parseLocaleKey(path);
  if (parsed) {
    lazyLoaders.set(`${parsed.locale}/${parsed.ns}`, loader);
  }
}

const enBootResources: Record<string, Record<string, unknown>> = {};
for (const [path, mod] of Object.entries(EN_BOOT_MODULES)) {
  const parsed = parseLocaleKey(path);
  if (parsed) enBootResources[parsed.ns] = mod.default;
}

const lazyLocaleBackend: BackendModule = {
  type: 'backend',
  init: () => undefined,
  read: (language, namespace, callback) => {
    const normalized = language.split('-')[0];
    const loader = lazyLoaders.get(`${normalized}/${namespace}`);
    if (!loader) {
      callback(null, {});
      return;
    }
    loader()
      .then((mod) => callback(null, mod.default))
      .catch((error: unknown) => {
        callback(error instanceof Error ? error : new Error(String(error)), false);
      });
  },
};

const loadedLocales = new Set<string>();
const inFlightLoads = new Map<DynamicLocale, Promise<void>>();

export async function ensureLocaleLoaded(language: string): Promise<void> {
  const normalized = language.split('-')[0];
  if (!DYNAMIC_LOCALES.has(normalized)) return;
  const locale = normalized as DynamicLocale;
  if (loadedLocales.has(locale)) return;

  const existing = inFlightLoads.get(locale);
  if (existing) return existing;

  const loadPromise = (async () => {
    const entries = Object.entries(LAZY_LOCALE_MODULES).filter(([path]) =>
      path.includes(`/locales/${locale}/`),
    );
    const loaded = await Promise.all(
      entries.map(async ([path, loader]) => {
        const parsed = parseLocaleKey(path);
        const mod = await loader();
        return parsed ? ([parsed.ns, mod.default] as const) : null;
      }),
    );
    for (const item of loaded) {
      if (item) i18n.addResourceBundle(locale, item[0], item[1], true, true);
    }
    loadedLocales.add(locale);
  })().finally(() => {
    inFlightLoads.delete(locale);
  });

  inFlightLoads.set(locale, loadPromise);
  return loadPromise;
}

export async function changeAppLanguage(language: string): Promise<void> {
  await ensureLocaleLoaded(language);
  await i18n.changeLanguage(language);
}

i18n
  .use(lazyLocaleBackend)
  .use(LanguageDetector)
  .use(initReactI18next)
  .init({
    resources: { en: enBootResources },
    partialBundledLanguages: true,
    fallbackLng: 'en',
    debug: false,
    react: { bindI18nStore: 'added', useSuspense: false },
    interpolation: { escapeValue: false },
    ns: [...BOOT_NAMESPACES],
    defaultNS: 'common',
  });

i18n.on('languageChanged', (lng) => {
  ensureLocaleLoaded(lng).catch((error) => {
    console.error(`Failed to load locale bundle for ${lng}:`, error);
  });
});

if (i18n.language) {
  ensureLocaleLoaded(i18n.language).catch((error) => {
    console.error(`Failed to load initial locale bundle for ${i18n.language}:`, error);
  });
}

export default i18n;
