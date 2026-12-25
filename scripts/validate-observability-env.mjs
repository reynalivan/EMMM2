import { pathToFileURL } from 'node:url';

const requiredWhenEnabled = [
  'EMMM_GRAFANA_OTLP_METRICS_ENDPOINT',
  'EMMM_GRAFANA_OTLP_AUTHORIZATION',
  'VITE_GRAFANA_FARO_URL',
];
const observabilityEnvironmentNames = new Set([
  ...requiredWhenEnabled,
  'VITE_GRAFANA_FARO_API_KEY',
  'VITE_GRAFANA_FARO_TRACING_ENABLED',
  'VITE_APP_VERSION',
]);

function loadProjectEnvironment() {
  const originalEnvironment = new Map(Object.entries(process.env));
  try {
    process.loadEnvFile('.env');
  } catch (error) {
    if (typeof error === 'object' && error !== null && 'code' in error && error.code === 'ENOENT') {
      return;
    }
    throw error;
  }

  for (const [name, value] of originalEnvironment) {
    if (!observabilityEnvironmentNames.has(name)) process.env[name] = value;
  }
  for (const name of Object.keys(process.env)) {
    if (!observabilityEnvironmentNames.has(name) && !originalEnvironment.has(name)) {
      delete process.env[name];
    }
  }
}

export function isHttpsUrl(value) {
  try {
    return new URL(value).protocol === 'https:';
  } catch {
    return false;
  }
}

export function validateUrl(name, expectedPath, env = process.env) {
  const value = env[name] ?? '';
  if (!isHttpsUrl(value)) {
    throw new Error(`${name} must be an HTTPS URL.`);
  }

  if (expectedPath && !new URL(value).pathname.endsWith(expectedPath)) {
    throw new Error(`${name} must end with ${expectedPath}.`);
  }
}

export function validateObservabilityEnv(env = process.env) {
  if (env.EMMM_REQUIRE_GRAFANA_OBSERVABILITY !== 'true') {
    return {
      required: false,
      message: 'Grafana observability is optional; configuration validation skipped.',
    };
  }

  const missing = requiredWhenEnabled.filter((name) => !(env[name] ?? '').trim());
  if (missing.length > 0) {
    throw new Error(`Missing required Grafana release configuration: ${missing.join(', ')}.`);
  }

  validateUrl('EMMM_GRAFANA_OTLP_METRICS_ENDPOINT', '/v1/metrics', env);
  validateUrl('VITE_GRAFANA_FARO_URL', undefined, env);
  return { required: true, message: 'Grafana observability release configuration is valid.' };
}

function main() {
  loadProjectEnvironment();
  const result = validateObservabilityEnv(process.env);
  console.log(result.message);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    main();
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 1;
  }
}
