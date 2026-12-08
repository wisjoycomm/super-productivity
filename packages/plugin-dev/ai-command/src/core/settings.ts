// Per-device settings, stored with the API keys in secret storage.

import {
  DEFAULT_MODEL,
  DEFAULT_PROVIDER,
  getProvider,
  isProviderId,
  type ProviderId,
} from './providers';

export interface Settings {
  provider: ProviderId;
  model: string;
  baseUrl: string;
  isApplyWithoutReview: boolean;
  isNoticeAccepted: boolean;
}

export const DEFAULT_SETTINGS: Settings = {
  provider: DEFAULT_PROVIDER,
  model: DEFAULT_MODEL,
  baseUrl: '',
  isApplyWithoutReview: false,
  isNoticeAccepted: false,
};

const parseJson = (raw: string | null): Partial<Settings> | null => {
  try {
    const value: unknown = raw ? JSON.parse(raw) : null;
    return value && typeof value === 'object' ? (value as Partial<Settings>) : null;
  } catch {
    // A corrupt value must not lock the panel; the next save overwrites it.
    return null;
  }
};

/** Reads stored settings; unknown or broken values fall back to the defaults. */
export const parseSettings = (raw: string | null): Settings => {
  const parsed = parseJson(raw);
  if (!parsed) return DEFAULT_SETTINGS;
  const provider = isProviderId(parsed.provider) ? parsed.provider : DEFAULT_PROVIDER;
  const fallbackModel = getProvider(provider).defaultModel;
  const model =
    typeof parsed.model === 'string' && parsed.model.trim()
      ? parsed.model.trim()
      : fallbackModel;
  const baseUrl = typeof parsed.baseUrl === 'string' ? parsed.baseUrl.trim() : '';
  return {
    provider,
    model,
    baseUrl,
    isApplyWithoutReview: parsed.isApplyWithoutReview === true,
    isNoticeAccepted: parsed.isNoticeAccepted === true,
  };
};
