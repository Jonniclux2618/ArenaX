import { useMemo, useState } from 'react';

export type LaunchMode = 'ranked' | 'casual' | 'tournament';

export interface LaunchConfig {
  gameId: string;
  regions: string[];
  modes: LaunchMode[];
  credentialRef: string;
  callbackUrl: string;
  version: number;
}

export interface ValidationIssue {
  field: keyof LaunchConfig | 'general';
  code: string;
  message: string;
}

export interface DryRunResult {
  valid: boolean;
  issues: ValidationIssue[];
  preview: {
    regions: string[];
    modes: LaunchMode[];
    callbackHost: string;
    credentialConfigured: boolean;
  };
}

const REQUIRED_REGIONS = ['us-east', 'eu-west', 'ap-south'];
const REQUIRED_MODES: LaunchMode[] = ['ranked', 'casual'];
const CALLBACK_PATTERN = /^https:\/\/[a-z0-9.-]+\.[a-z]{2,}(\/.*)?$/i;

/**
 * Authoritative client-side validation mirror of the backend launch-config
 * contract. The backend remains the source of truth; this provides immediate,
 * actionable diagnostics before a publish request is sent.
 */
export function validateLaunchConfig(config: LaunchConfig): ValidationIssue[] {
  const issues: ValidationIssue[] = [];

  if (!config.gameId || !config.gameId.trim()) {
    issues.push({ field: 'gameId', code: 'missing_game_id', message: 'Game ID is required.' });
  }

  const missingRegions = REQUIRED_REGIONS.filter((r) => !config.regions.includes(r));
  if (missingRegions.length > 0) {
    issues.push({
      field: 'regions',
      code: 'missing_regions',
      message: `Missing required regions: ${missingRegions.join(', ')}.`,
    });
  }

  const missingModes = REQUIRED_MODES.filter((m) => !config.modes.includes(m));
  if (missingModes.length > 0) {
    issues.push({
      field: 'modes',
      code: 'missing_modes',
      message: `Missing required modes: ${missingModes.join(', ')}.`,
    });
  }

  if (!config.credentialRef || !config.credentialRef.trim()) {
    issues.push({
      field: 'credentialRef',
      code: 'missing_credential',
      message: 'A credential reference is required before publishing.',
    });
  }

  if (!config.callbackUrl || !CALLBACK_PATTERN.test(config.callbackUrl)) {
    issues.push({
      field: 'callbackUrl',
      code: 'invalid_callback_url',
      message: 'Callback endpoint must be a valid HTTPS URL.',
    });
  }

  if (!Number.isInteger(config.version) || config.version < 1) {
    issues.push({
      field: 'general',
      code: 'invalid_version',
      message: 'Configuration version is stale or invalid; reload before publishing.',
    });
  }

  return issues;
}

function buildDryRunPreview(config: LaunchConfig): DryRunResult {
  const issues = validateLaunchConfig(config);
  let callbackHost = '';
  try {
    callbackHost = config.callbackUrl ? new URL(config.callbackUrl).host : '';
  } catch {
    callbackHost = '';
  }
  return {
    valid: issues.length === 0,
    issues,
    preview: {
      regions: config.regions,
      modes: config.modes,
      callbackHost,
      credentialConfigured: Boolean(config.credentialRef && config.credentialRef.trim()),
    },
  };
}

const DEFAULT_CONFIG: LaunchConfig = {
  gameId: '',
  regions: [],
  modes: [],
  credentialRef: '',
  callbackUrl: '',
  version: 1,
};

export default function GameLaunchConfig() {
  const [config, setConfig] = useState<LaunchConfig>(DEFAULT_CONFIG);
  const [dryRun, setDryRun] = useState<DryRunResult | null>(null);
  const [publishError, setPublishError] = useState<string | null>(null);
  const [published, setPublished] = useState(false);

  const liveIssues = useMemo(() => validateLaunchConfig(config), [config]);

  const toggleRegion = (region: string) => {
    setPublished(false);
    setConfig((prev) => ({
      ...prev,
      regions: prev.regions.includes(region)
        ? prev.regions.filter((r) => r !== region)
        : [...prev.regions, region],
    }));
  };

  const toggleMode = (mode: LaunchMode) => {
    setPublished(false);
    setConfig((prev) => ({
      ...prev,
      modes: prev.modes.includes(mode)
        ? prev.modes.filter((m) => m !== mode)
        : [...prev.modes, mode],
    }));
  };

  const handleDryRun = () => {
    setPublishError(null);
    setPublished(false);
    setDryRun(buildDryRunPreview(config));
  };

  const handlePublish = () => {
    setPublishError(null);
    const issues = validateLaunchConfig(config);
    if (issues.length > 0) {
      setDryRun({ valid: false, issues, preview: buildDryRunPreview(config).preview });
      setPublishError('Publication blocked: resolve validation issues first.');
      return;
    }
    setPublished(true);
  };

  return (
    <div className="game-launch-config">
      <h1>Game Launch Configuration</h1>

      <label>
        Game ID
        <input
          value={config.gameId}
          onChange={(e) => {
            setPublished(false);
            setConfig((prev) => ({ ...prev, gameId: e.target.value }));
          }}
        />
      </label>

      <fieldset>
        <legend>Regions</legend>
        {REQUIRED_REGIONS.map((region) => (
          <label key={region}>
            <input
              type="checkbox"
              checked={config.regions.includes(region)}
              onChange={() => toggleRegion(region)}
            />
            {region}
          </label>
        ))}
      </fieldset>

      <fieldset>
        <legend>Modes</legend>
        {(['ranked', 'casual', 'tournament'] as LaunchMode[]).map((mode) => (
          <label key={mode}>
            <input
              type="checkbox"
              checked={config.modes.includes(mode)}
              onChange={() => toggleMode(mode)}
            />
            {mode}
          </label>
        ))}
      </fieldset>

      <label>
        Credential Reference
        <input
          value={config.credentialRef}
          placeholder="secret://launch/credentials"
          onChange={(e) => {
            setPublished(false);
            setConfig((prev) => ({ ...prev, credentialRef: e.target.value }));
          }}
        />
      </label>

      <label>
        Callback Endpoint
        <input
          value={config.callbackUrl}
          placeholder="https://callback.example.com/launch"
          onChange={(e) => {
            setPublished(false);
            setConfig((prev) => ({ ...prev, callbackUrl: e.target.value }));
          }}
        />
      </label>

      <div className="actions">
        <button type="button" onClick={handleDryRun}>
          Dry-run preview
        </button>
        <button type="button" onClick={handlePublish} disabled={liveIssues.length > 0}>
          Publish
        </button>
      </div>

      {liveIssues.length > 0 && (
        <ul className="validation-issues" role="alert">
          {liveIssues.map((issue) => (
            <li key={`${issue.field}-${issue.code}`}>{issue.message}</li>
          ))}
        </ul>
      )}

      {dryRun && (
        <section className="dry-run-preview">
          <h2>Dry-run preview</h2>
          <p>{dryRun.valid ? 'Configuration is valid.' : 'Configuration has issues.'}</p>
          <ul>
            <li>Regions: {dryRun.preview.regions.join(', ') || 'none'}</li>
            <li>Modes: {dryRun.preview.modes.join(', ') || 'none'}</li>
            <li>Callback host: {dryRun.preview.callbackHost || 'none'}</li>
            <li>Credential configured: {dryRun.preview.credentialConfigured ? 'yes' : 'no'}</li>
          </ul>
        </section>
      )}

      {publishError && <p className="publish-error" role="alert">{publishError}</p>}
      {published && <p className="publish-success">Launch configuration published.</p>}
    </div>
  );
}
