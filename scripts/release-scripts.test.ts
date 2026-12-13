import { describe, expect, it } from 'vitest';
import { parseArguments, updateCargoLockSource, versionPattern } from './prepare-release.mjs';
import { isHttpsUrl, validateObservabilityEnv } from './validate-observability-env.mjs';

describe('prepare-release script', () => {
  it('accepts strict MAJOR.MINOR.PATCH versions and rejects pre-release tags', () => {
    expect(versionPattern.test('2.0.2')).toBe(true);
    expect(versionPattern.test('2.0.2-rc.1')).toBe(false);
    expect(versionPattern.test('v2.0.2')).toBe(false);

    expect(parseArguments(['--version', '2.1.0', '--create-tag'])).toEqual({
      version: '2.1.0',
      createTag: true,
    });
    expect(parseArguments(['--version', '2.1.0-beta.1'])).toBeNull();
  });

  it('updates only the emmm package version in Cargo.lock', () => {
    const sampleLock = `[[package]]
name = "adblock"
version = "0.9.0"

[[package]]
name = "emmm"
version = "2.0.2"
dependencies = []
`;
    const updated = updateCargoLockSource(sampleLock, '2.0.3', 'Cargo.lock');
    expect(updated).toContain('name = "adblock"\nversion = "0.9.0"');
    expect(updated).toContain('name = "emmm"\nversion = "2.0.3"');
  });
});

describe('validate-observability-env script', () => {
  it('skips validation when observability is optional', () => {
    expect(validateObservabilityEnv({}).required).toBe(false);
  });

  it('rejects missing env vars, non-HTTPS URLs, and invalid OTLP paths when required', () => {
    expect(() => validateObservabilityEnv({ EMMM_REQUIRE_GRAFANA_OBSERVABILITY: 'true' })).toThrow(
      /Missing required Grafana release configuration/,
    );

    expect(isHttpsUrl('https://otlp.example.com/v1/metrics')).toBe(true);
    expect(isHttpsUrl('http://otlp.example.com/v1/metrics')).toBe(false);

    expect(() =>
      validateObservabilityEnv({
        EMMM_REQUIRE_GRAFANA_OBSERVABILITY: 'true',
        EMMM_GRAFANA_OTLP_METRICS_ENDPOINT: 'https://otlp.example.com/wrong',
        EMMM_GRAFANA_OTLP_AUTHORIZATION: 'Basic abc',
        VITE_GRAFANA_FARO_URL: 'https://faro.example.com/collect',
      }),
    ).toThrow(/must end with \/v1\/metrics/);

    expect(
      validateObservabilityEnv({
        EMMM_REQUIRE_GRAFANA_OBSERVABILITY: 'true',
        EMMM_GRAFANA_OTLP_METRICS_ENDPOINT: 'https://otlp.example.com/v1/metrics',
        EMMM_GRAFANA_OTLP_AUTHORIZATION: 'Basic abc',
        VITE_GRAFANA_FARO_URL: 'https://faro.example.com/collect',
      }).required,
    ).toBe(true);
  });
});
