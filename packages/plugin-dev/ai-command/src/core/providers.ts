// Multi-provider HTTP request/response adapters for AI Command.
// Built-in cloud providers route through the host's PluginAPI.request() (gated by
// manifest allowedHosts + permissions); custom/local OpenAI-compatible endpoints
// use direct fetch() from the panel iframe.

import { SYSTEM_PROMPT, TOOLS, userMessage } from './prompt';
import type { ModelContext, ToolCall } from './types';

export type ProviderId =
  | 'anthropic'
  | 'openai'
  | 'gemini'
  | 'openrouter'
  | 'groq'
  | 'deepseek'
  | 'custom';

export type WireFormat = 'anthropic' | 'openai' | 'gemini';

export interface ModelOption {
  id: string;
  label: string;
}

export interface ProviderConfig {
  id: ProviderId;
  label: string;
  wire: WireFormat;
  defaultBaseUrl: string;
  defaultModel: string;
  models: readonly ModelOption[];
  requiresApiKey: boolean;
  apiKeyLabel: string;
  apiKeyPlaceholder: string;
  /** True for built-in hosts routed via PluginAPI.request; false for custom URLs via fetch. */
  useHostRequest: boolean;
  /** Display name used in the privacy notice. */
  recipientName: string;
}

export const ANTHROPIC_API_VERSION = '2026-10-21';
// Under the iframe bridge's own 30 s call timeout (plugin-iframe.util.ts), so
// the host request ends first and its error is the one the user sees.
export const TIMEOUT_MS = 25_000;
const MAX_TOKENS = 4096;

export const PROVIDERS: readonly ProviderConfig[] = [
  {
    id: 'anthropic',
    label: 'Anthropic (Claude)',
    wire: 'anthropic',
    defaultBaseUrl: 'https://api.anthropic.com/v1/messages',
    defaultModel: 'claude-sonnet-5-5',
    models: [
      { id: 'claude-haiku-5-5', label: 'Claude Haiku 5.5: fastest, cheapest' },
      { id: 'claude-sonnet-5-5', label: 'Claude Sonnet 5.5: balanced' },
      { id: 'claude-opus-5-5', label: 'Claude Opus 5.5: most careful, slowest' },
    ],
    requiresApiKey: true,
    apiKeyLabel: 'Anthropic API key',
    apiKeyPlaceholder: 'sk-ant-…',
    useHostRequest: true,
    recipientName: 'Anthropic',
  },
  {
    id: 'openai',
    label: 'OpenAI',
    wire: 'openai',
    defaultBaseUrl: 'https://api.openai.com/v1',
    defaultModel: 'gpt-5.4-mini',
    models: [
      { id: 'gpt-5.4-mini', label: 'GPT-5.4 mini: fast, balanced' },
      { id: 'gpt-5.4', label: 'GPT-5.4: most capable' },
      { id: 'gpt-4.1-mini', label: 'GPT-4.1 mini: fast, low cost' },
      { id: 'o4-mini', label: 'o4-mini: reasoning' },
    ],
    requiresApiKey: true,
    apiKeyLabel: 'OpenAI API key',
    apiKeyPlaceholder: 'sk-…',
    useHostRequest: true,
    recipientName: 'OpenAI',
  },
  {
    id: 'gemini',
    label: 'Google Gemini',
    wire: 'gemini',
    defaultBaseUrl: 'https://generativelanguage.googleapis.com/v1beta',
    defaultModel: 'gemini-2.5-flash',
    models: [
      { id: 'gemini-2.5-flash', label: 'Gemini 2.5 Flash: fast, balanced' },
      { id: 'gemini-2.5-pro', label: 'Gemini 2.5 Pro: most capable' },
      { id: 'gemini-2.5-flash-lite', label: 'Gemini 2.5 Flash-Lite: fastest, cheapest' },
    ],
    requiresApiKey: true,
    apiKeyLabel: 'Gemini API key',
    apiKeyPlaceholder: 'AIza…',
    useHostRequest: true,
    recipientName: 'Google Gemini',
  },
  {
    id: 'openrouter',
    label: 'OpenRouter',
    wire: 'openai',
    defaultBaseUrl: 'https://openrouter.ai/api/v1',
    defaultModel: 'anthropic/claude-sonnet-4',
    models: [
      { id: 'anthropic/claude-sonnet-4', label: 'Claude Sonnet 4 (via OpenRouter)' },
      { id: 'openai/gpt-4.1-mini', label: 'GPT-4.1 mini (via OpenRouter)' },
      { id: 'google/gemini-2.5-flash', label: 'Gemini 2.5 Flash (via OpenRouter)' },
      {
        id: 'deepseek/deepseek-chat-v3-0324',
        label: 'DeepSeek V3 (via OpenRouter)',
      },
    ],
    requiresApiKey: true,
    apiKeyLabel: 'OpenRouter API key',
    apiKeyPlaceholder: 'sk-or-…',
    useHostRequest: true,
    recipientName: 'OpenRouter',
  },
  {
    id: 'groq',
    label: 'Groq',
    wire: 'openai',
    defaultBaseUrl: 'https://api.groq.com/openai/v1',
    defaultModel: 'llama-3.3-70b-versatile',
    models: [
      { id: 'llama-3.3-70b-versatile', label: 'Llama 3.3 70B Versatile: fast' },
      {
        id: 'meta-llama/llama-4-scout-17b-16e-instruct',
        label: 'Llama 4 Scout 17B: fastest',
      },
      { id: 'qwen-qwq-32b', label: 'Qwen QwQ 32B: reasoning' },
    ],
    requiresApiKey: true,
    apiKeyLabel: 'Groq API key',
    apiKeyPlaceholder: 'gsk_…',
    useHostRequest: true,
    recipientName: 'Groq',
  },
  {
    id: 'deepseek',
    label: 'DeepSeek',
    wire: 'openai',
    defaultBaseUrl: 'https://api.deepseek.com',
    defaultModel: 'deepseek-chat',
    models: [
      { id: 'deepseek-chat', label: 'DeepSeek Chat: fast, balanced' },
      { id: 'deepseek-reasoner', label: 'DeepSeek Reasoner: reasoning' },
    ],
    requiresApiKey: true,
    apiKeyLabel: 'DeepSeek API key',
    apiKeyPlaceholder: 'sk-…',
    useHostRequest: true,
    recipientName: 'DeepSeek',
  },
  {
    id: 'custom',
    label: 'Custom (OpenAI-compatible / Ollama)',
    wire: 'openai',
    defaultBaseUrl: 'http://localhost:11434/v1',
    defaultModel: 'qwen2.5:14b',
    models: [],
    requiresApiKey: false,
    apiKeyLabel: 'API key (optional for local servers)',
    apiKeyPlaceholder: 'Optional bearer token',
    useHostRequest: false,
    recipientName: 'your configured AI endpoint',
  },
];

export const PROVIDER_MAP: Record<ProviderId, ProviderConfig> = Object.fromEntries(
  PROVIDERS.map((p) => [p.id, p]),
) as Record<ProviderId, ProviderConfig>;

export const DEFAULT_PROVIDER: ProviderId = 'anthropic';
export const DEFAULT_MODEL = PROVIDER_MAP[DEFAULT_PROVIDER].defaultModel;
export const MODELS = PROVIDER_MAP[DEFAULT_PROVIDER].models;

export const isProviderId = (v: unknown): v is ProviderId =>
  typeof v === 'string' && Object.prototype.hasOwnProperty.call(PROVIDER_MAP, v);

export const getProvider = (id: ProviderId): ProviderConfig => PROVIDER_MAP[id];

/** Keeps the legacy secret key for Anthropic so existing saved keys remain intact. */
export const secretKeyForProvider = (id: ProviderId): string =>
  id === 'anthropic' ? 'anthropicApiKey' : `apiKey:${id}`;

export type RequestFn = (
  url: string,
  options: Record<string, unknown>,
) => Promise<unknown>;

export interface ModelAnswer {
  calls: ToolCall[];
  /** Plain text the model wrote outside the tools, if any. */
  text: string;
}

const isRecord = (v: unknown): v is Record<string, unknown> =>
  typeof v === 'object' && v !== null && !Array.isArray(v);

const stripAdditionalProperties = (
  schema: Record<string, unknown>,
): Record<string, unknown> => {
  const out: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(schema)) {
    if (k === 'additionalProperties') continue;
    if (k === 'properties' && isRecord(v)) {
      const props: Record<string, unknown> = {};
      for (const [propName, propSchema] of Object.entries(v)) {
        props[propName] = isRecord(propSchema)
          ? stripAdditionalProperties(propSchema)
          : propSchema;
      }
      out[k] = props;
    } else if (isRecord(v)) {
      out[k] = stripAdditionalProperties(v);
    } else if (Array.isArray(v)) {
      out[k] = v.map((item) => (isRecord(item) ? stripAdditionalProperties(item) : item));
    } else {
      out[k] = v;
    }
  }
  return out;
};

export const resolveEndpoint = (
  provider: ProviderId,
  model: string,
  customBaseUrl?: string,
): string => {
  const cfg = getProvider(provider);
  if (cfg.wire === 'anthropic') {
    return cfg.defaultBaseUrl;
  }
  if (cfg.wire === 'gemini') {
    const cleanModel = model.replace(/^models\//, '');
    return `${cfg.defaultBaseUrl}/models/${encodeURIComponent(cleanModel)}:generateContent`;
  }
  const rawBase =
    provider === 'custom'
      ? customBaseUrl?.trim() || cfg.defaultBaseUrl
      : cfg.defaultBaseUrl;
  if (provider === 'custom') {
    let parsed: URL;
    try {
      parsed = new URL(rawBase);
    } catch {
      throw new Error('Enter a valid http:// or https:// base URL in settings.');
    }
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
      throw new Error('Enter a valid http:// or https:// base URL in settings.');
    }
  }
  const trimmed = rawBase.replace(/\/+$/, '');
  return trimmed.endsWith('/chat/completions') ? trimmed : `${trimmed}/chat/completions`;
};

export const buildRequestHeaders = (
  provider: ProviderId,
  apiKey: string,
): Record<string, string> => {
  const cfg = getProvider(provider);
  if (cfg.wire === 'anthropic') {
    return {
      'content-type': 'application/json',
      'x-api-key': apiKey,
      'anthropic-version': ANTHROPIC_API_VERSION,
      // The key is the user's own and stays on their device; the call goes straight to Anthropic.
      'anthropic-dangerous-direct-browser-access': 'true',
    };
  }
  if (cfg.wire === 'gemini') {
    return {
      'content-type': 'application/json',
      'x-goog-api-key': apiKey,
    };
  }
  const headers: Record<string, string> = {
    'content-type': 'application/json',
  };
  if (apiKey.trim()) {
    headers.authorization = `Bearer ${apiKey.trim()}`;
  }
  if (provider === 'openrouter') {
    headers['x-title'] = 'Super Productivity';
  }
  return headers;
};

export const buildRequestBody = (
  provider: ProviderId,
  model: string,
  ctx: ModelContext,
  input: { request: string; retryNote?: string },
): Record<string, unknown> => {
  const cfg = getProvider(provider);
  const promptText = userMessage(ctx, input.request, input.retryNote);

  if (cfg.wire === 'anthropic') {
    return {
      model,
      max_tokens: MAX_TOKENS,
      output_config: { effort: 'low' },
      system: [
        { type: 'text', text: SYSTEM_PROMPT, cache_control: { type: 'ephemeral' } },
      ],
      tools: TOOLS,
      tool_choice: { type: 'auto' },
      messages: [{ role: 'user', content: promptText }],
    };
  }

  if (cfg.wire === 'gemini') {
    return {
      systemInstruction: { parts: [{ text: SYSTEM_PROMPT }] },
      contents: [{ role: 'user', parts: [{ text: promptText }] }],
      tools: [
        {
          functionDeclarations: TOOLS.map((t) => ({
            name: t.name,
            description: t.description,
            parameters: stripAdditionalProperties(t.input_schema),
          })),
        },
      ],
      toolConfig: { functionCallingConfig: { mode: 'AUTO' } },
      generationConfig: { maxOutputTokens: MAX_TOKENS },
    };
  }

  const maxTokensField =
    provider === 'openai'
      ? { max_completion_tokens: MAX_TOKENS }
      : { max_tokens: MAX_TOKENS };

  return {
    model,
    ...maxTokensField,
    messages: [
      { role: 'system', content: SYSTEM_PROMPT },
      { role: 'user', content: promptText },
    ],
    tools: TOOLS.map((t) => ({
      type: 'function',
      function: {
        name: t.name,
        description: t.description,
        parameters: t.input_schema,
      },
    })),
    tool_choice: 'auto',
  };
};

const UNREADABLE_ERROR = 'The AI service sent an answer this plugin cannot read.';
const REFUSAL_ERROR = 'The model declined this request. Nothing was changed.';
const CUT_OFF_ERROR = 'The answer was cut off. Try a smaller request.';

const parseAnthropicAnswer = (response: unknown): ModelAnswer => {
  if (!isRecord(response) || !Array.isArray(response.content)) {
    throw new Error(UNREADABLE_ERROR);
  }
  if (response.stop_reason === 'refusal') {
    throw new Error(REFUSAL_ERROR);
  }
  if (response.stop_reason === 'max_tokens') {
    throw new Error(CUT_OFF_ERROR);
  }
  const blocks = response.content.filter(isRecord);
  return {
    calls: blocks
      .filter((b) => b.type === 'tool_use' && typeof b.name === 'string')
      .map((b) => ({ name: b.name as string, input: b.input })),
    text: blocks
      .filter((b) => b.type === 'text' && typeof b.text === 'string')
      .map((b) => (b.text as string).trim())
      .filter(Boolean)
      .join(' '),
  };
};

const parseToolArgs = (raw: unknown): unknown => {
  if (isRecord(raw)) return raw;
  if (typeof raw !== 'string') return undefined;
  try {
    return JSON.parse(raw);
  } catch {
    return undefined;
  }
};

const extractOpenAiText = (content: unknown): string => {
  if (typeof content === 'string') return content.trim();
  if (!Array.isArray(content)) return '';
  return content
    .filter(isRecord)
    .filter((b) => b.type === 'text' && typeof b.text === 'string')
    .map((b) => (b.text as string).trim())
    .filter(Boolean)
    .join(' ');
};

const parseOpenAiAnswer = (response: unknown): ModelAnswer => {
  if (
    !isRecord(response) ||
    !Array.isArray(response.choices) ||
    !response.choices.length ||
    !isRecord(response.choices[0])
  ) {
    throw new Error(UNREADABLE_ERROR);
  }
  const choice = response.choices[0];
  if (choice.finish_reason === 'content_filter') {
    throw new Error(REFUSAL_ERROR);
  }
  if (choice.finish_reason === 'length') {
    throw new Error(CUT_OFF_ERROR);
  }
  const message = choice.message;
  if (!isRecord(message)) {
    throw new Error(UNREADABLE_ERROR);
  }
  if (typeof message.refusal === 'string' && message.refusal.trim()) {
    throw new Error(REFUSAL_ERROR);
  }
  const toolCalls = Array.isArray(message.tool_calls)
    ? message.tool_calls.filter(isRecord)
    : [];
  return {
    calls: toolCalls
      .filter((tc) => isRecord(tc.function) && typeof tc.function.name === 'string')
      .map((tc) => {
        const fn = tc.function as Record<string, unknown>;
        return {
          name: fn.name as string,
          input: parseToolArgs(fn.arguments),
        };
      }),
    text: extractOpenAiText(message.content),
  };
};

const GEMINI_REFUSAL_REASONS = new Set([
  'SAFETY',
  'PROHIBITED_CONTENT',
  'BLOCKLIST',
  'RECITATION',
  'SPII',
]);

const parseGeminiAnswer = (response: unknown): ModelAnswer => {
  if (!isRecord(response)) {
    throw new Error(UNREADABLE_ERROR);
  }
  if (
    isRecord(response.promptFeedback) &&
    typeof response.promptFeedback.blockReason === 'string'
  ) {
    throw new Error(REFUSAL_ERROR);
  }
  if (
    !Array.isArray(response.candidates) ||
    !response.candidates.length ||
    !isRecord(response.candidates[0])
  ) {
    throw new Error(UNREADABLE_ERROR);
  }
  const candidate = response.candidates[0];
  const finishReason =
    typeof candidate.finishReason === 'string' ? candidate.finishReason : '';
  if (GEMINI_REFUSAL_REASONS.has(finishReason)) {
    throw new Error(REFUSAL_ERROR);
  }
  if (finishReason === 'MAX_TOKENS') {
    throw new Error(CUT_OFF_ERROR);
  }
  if (!isRecord(candidate.content)) {
    throw new Error(UNREADABLE_ERROR);
  }
  const parts = Array.isArray(candidate.content.parts)
    ? candidate.content.parts.filter(isRecord)
    : [];
  const calls: ToolCall[] = [];
  const texts: string[] = [];
  for (const part of parts) {
    if (isRecord(part.functionCall) && typeof part.functionCall.name === 'string') {
      calls.push({
        name: part.functionCall.name,
        input: part.functionCall.args ?? {},
      });
    } else if (typeof part.text === 'string' && part.thought !== true) {
      const trimmed = part.text.trim();
      if (trimmed) texts.push(trimmed);
    }
  }
  return { calls, text: texts.join(' ') };
};

export const parseProviderAnswer = (wire: WireFormat, response: unknown): ModelAnswer => {
  if (wire === 'anthropic') return parseAnthropicAnswer(response);
  if (wire === 'gemini') return parseGeminiAnswer(response);
  return parseOpenAiAnswer(response);
};

const STATUS_MESSAGES: Record<number, string> = {
  400: 'The AI service rejected the request. Check the model and settings.',
  401: 'The API key was not accepted. Check it in the settings.',
  403: 'This API key may not use this model. Check your provider account.',
  404: 'The model or endpoint was not found. Check your settings.',
  429: 'Too many requests or no credit left on your provider account. Try again in a minute.',
  529: 'The AI service is busy. Try again in a minute.',
};

/** A plain sentence for any failure of the call itself. Nothing was changed in every case. */
export const errorMessage = (err: unknown, isOnline: boolean): string => {
  const msg = err instanceof Error ? err.message : String(err);
  const status = Number(/status (\d{3})/.exec(msg)?.[1]);
  if (STATUS_MESSAGES[status]) return STATUS_MESSAGES[status];
  if (status >= 500) return 'The AI service had a problem. Try again in a minute.';
  if (/timed out|timeout|aborted/i.test(msg))
    return 'The AI service took too long to answer. Try again.';
  if (!isOnline) return 'You are offline. Nothing was sent.';
  if (/^\[PluginHttp\] request failed/.test(msg)) {
    return 'Could not reach the AI service. Check your connection.';
  }
  if (/failed to fetch|networkerror/i.test(msg)) {
    return 'Could not reach the AI service. Check the URL, connection, and CORS settings.';
  }
  return (
    msg.replace(/^\[PluginHttp\]\s*/, '') || 'Something went wrong. Nothing was changed.'
  );
};

export interface AskModelDeps {
  request: RequestFn;
  provider: ProviderId;
  apiKey: string;
  model: string;
  baseUrl?: string;
}

/** One call. `request` is either PluginAPI.request (cloud) or fetchRequestFn (custom). */
export const askModel = async (
  deps: AskModelDeps,
  ctx: ModelContext,
  input: { request: string; retryNote?: string },
): Promise<ModelAnswer> => {
  const cfg = getProvider(deps.provider);
  const url = resolveEndpoint(deps.provider, deps.model, deps.baseUrl);
  const headers = buildRequestHeaders(deps.provider, deps.apiKey);
  const body = buildRequestBody(deps.provider, deps.model, ctx, input);
  const response = await deps.request(url, {
    method: 'POST',
    headers,
    body,
    timeout: TIMEOUT_MS,
  });
  return parseProviderAnswer(cfg.wire, response);
};
