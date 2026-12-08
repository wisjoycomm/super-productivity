import { test } from 'node:test';
import assert from 'node:assert/strict';
import { DEFAULT_SETTINGS, parseSettings } from './settings';

test('broken or unknown stored settings fall back to the defaults', () => {
  assert.deepEqual(parseSettings(null), DEFAULT_SETTINGS);
  assert.deepEqual(parseSettings('{not json'), DEFAULT_SETTINGS);
  assert.deepEqual(parseSettings('null'), DEFAULT_SETTINGS);
  assert.deepEqual(
    parseSettings('{"provider":"unknown","model":"","isApplyWithoutReview":"yes"}'),
    DEFAULT_SETTINGS,
  );
});

test('migrates legacy settings without provider to anthropic and preserves model', () => {
  assert.deepEqual(
    parseSettings('{"model":"claude-opus-5-5","isApplyWithoutReview":true}'),
    {
      ...DEFAULT_SETTINGS,
      provider: 'anthropic',
      model: 'claude-opus-5-5',
      isApplyWithoutReview: true,
    },
  );
});

test('parses multi-provider settings, custom models, and baseUrl', () => {
  assert.deepEqual(
    parseSettings(
      JSON.stringify({
        provider: 'custom',
        model: ' qwen2.5:14b ',
        baseUrl: ' http://localhost:11434/v1 ',
        isApplyWithoutReview: false,
        isNoticeAccepted: true,
      }),
    ),
    {
      provider: 'custom',
      model: 'qwen2.5:14b',
      baseUrl: 'http://localhost:11434/v1',
      isApplyWithoutReview: false,
      isNoticeAccepted: true,
    },
  );
});
