// The one-time notice (§ 6.1, § 13 of the plan) and the settings form.

import {
  getProvider,
  PROVIDERS,
  resolveEndpoint,
  type ProviderConfig,
  type ProviderId,
} from '../core/providers';
import type { Settings } from '../core/settings';
import { button, el } from './dom';

export interface SetupInput {
  apiKeyStatus: Record<ProviderId, boolean>;
  settings: Settings;
  isFirstRun: boolean;
}

export interface SetupActions {
  /** Saves the form. `apiKey` is empty when the user kept the stored key. */
  save(apiKey: string, settings: Settings): Promise<void>;
  clearKey(provider: ProviderId): Promise<void>;
  preview(): Promise<string>;
  close(): void;
}

const CUSTOM_MODEL_SENTINEL = '__custom__';

const SENT = [
  'Your request, as text.',
  'The day: date, weekday and free minutes today.',
  'The names of your projects and tags.',
  'The relevant tasks: open tasks on Today, overdue or with a deadline in the next 7 days (up to 80), the tasks listed in this panel, and up to 30 tasks whose title, project or tag matches your words. For each: title, done or not, estimate, time spent, day, deadline, priority, project, tags, its parent, and whether it repeats or has a time or reminder.',
];

const notice = (cfg: ProviderConfig, actions: SetupActions): HTMLElement => {
  const box = el('section', 'notice');
  box.append(
    el(
      'p',
      undefined,
      `AI Command sends each request to ${cfg.recipientName}, using your own configuration. Your provider handles the data under its terms. Each request sends:`,
    ),
  );
  const list = el('ul');
  SENT.forEach((s) => list.append(el('li', undefined, s)));
  box.append(list);
  box.append(
    el(
      'p',
      'muted',
      'Not sent: task ids, notes, attachments, worklogs, audio. Dictation runs in your system, under its own terms.',
    ),
  );
  box.append(
    el(
      'p',
      'muted',
      'AI can misunderstand. Check the changes before applying them. "Apply without review" applies small changes without asking.',
    ),
  );
  box.append(
    el(
      'p',
      'muted',
      // Plugin shortcuts carry no default key (§ 12); binding is the host's job.
      'To open AI Command with a key, set one under Settings → Keyboard Shortcuts → Plugin Shortcuts. Ctrl+Shift+K is free by default.',
    ),
  );
  const pre = el('pre');
  pre.hidden = true;
  box.append(
    button(
      'Show what would be sent',
      () => {
        actions
          .preview()
          .then((json) => {
            pre.textContent = json;
          })
          .catch((e: unknown) => {
            pre.textContent = `Could not read your tasks: ${e instanceof Error ? e.message : String(e)}`;
          })
          .finally(() => {
            pre.hidden = false;
          });
      },
      'btn-outline',
    ),
    pre,
  );
  return box;
};

const providerField = (
  selected: ProviderId,
  onChange: (next: ProviderId) => void,
): HTMLElement => {
  const label = el('label', 'field', 'Provider');
  const select = el('select');
  PROVIDERS.forEach((p) => {
    const option = el('option', undefined, p.label);
    option.value = p.id;
    option.selected = p.id === selected;
    select.append(option);
  });
  select.addEventListener('change', () => onChange(select.value as ProviderId));
  label.append(select);
  return label;
};

const baseUrlField = (
  cfg: ProviderConfig,
  value: string,
): { node: HTMLElement; input: HTMLInputElement } => {
  const wrap = el('div', 'stack');
  const label = el('label', 'field', 'Base URL');
  const input = el('input');
  input.type = 'url';
  input.autocomplete = 'off';
  input.placeholder = cfg.defaultBaseUrl;
  input.value = value || cfg.defaultBaseUrl;
  label.append(input);
  wrap.append(
    label,
    el(
      'p',
      'muted',
      'OpenAI-compatible /chat/completions endpoint. Local servers like Ollama may require CORS enabled.',
    ),
  );
  return { node: wrap, input };
};

const keyField = (
  cfg: ProviderConfig,
  hasKey: boolean,
  onClear: () => void,
): { node: HTMLElement; key: HTMLInputElement } => {
  const label = el('label', 'field', cfg.apiKeyLabel);
  const key = el('input');
  key.type = 'password';
  key.autocomplete = 'off';
  key.placeholder = hasKey
    ? 'Saved on this device. Enter a new key to replace it.'
    : cfg.apiKeyPlaceholder;
  label.append(key);
  if (!hasKey) return { node: label, key };
  const wrap = el('div', 'stack');
  wrap.append(label, button('Remove key from this device', onClear, 'btn-outline'));
  return { node: wrap, key };
};

const modelField = (
  cfg: ProviderConfig,
  currentModel: string,
  onModelChange: (next: string) => void,
): { node: HTMLElement; getModel: () => string } => {
  if (!cfg.models.length) {
    const label = el('label', 'field', 'Model ID');
    const customInput = el('input');
    customInput.type = 'text';
    customInput.autocomplete = 'off';
    customInput.placeholder = cfg.defaultModel;
    customInput.value = currentModel || cfg.defaultModel;
    customInput.addEventListener('input', () => onModelChange(customInput.value));
    label.append(customInput);
    return { node: label, getModel: () => customInput.value.trim() };
  }

  const wrap = el('div', 'stack');
  const label = el('label', 'field', 'Model');
  const select = el('select');
  const isPreset = cfg.models.some((m) => m.id === currentModel);

  cfg.models.forEach((m) => {
    const option = el('option', undefined, m.label);
    option.value = m.id;
    option.selected = isPreset && m.id === currentModel;
    select.append(option);
  });
  const customOpt = el('option', undefined, 'Custom model ID…');
  customOpt.value = CUSTOM_MODEL_SENTINEL;
  customOpt.selected = !isPreset;
  select.append(customOpt);
  label.append(select);

  const customLabel = el('label', 'field', 'Custom model ID');
  const customInput = el('input');
  customInput.type = 'text';
  customInput.autocomplete = 'off';
  customInput.placeholder = cfg.defaultModel;
  customInput.value = isPreset ? '' : currentModel;
  customLabel.append(customInput);
  customLabel.hidden = isPreset;

  select.addEventListener('change', () => {
    const isCustom = select.value === CUSTOM_MODEL_SENTINEL;
    customLabel.hidden = !isCustom;
    if (isCustom) {
      onModelChange(customInput.value);
      customInput.focus();
    } else {
      onModelChange(select.value);
    }
  });
  customInput.addEventListener('input', () => {
    if (select.value === CUSTOM_MODEL_SENTINEL) onModelChange(customInput.value);
  });

  wrap.append(label, customLabel);
  return {
    node: wrap,
    getModel: () =>
      select.value === CUSTOM_MODEL_SENTINEL ? customInput.value.trim() : select.value,
  };
};

const reviewField = (
  checked: boolean,
  onChange: (next: boolean) => void,
): { node: HTMLElement; check: HTMLInputElement } => {
  const label = el('label', 'check');
  const check = el('input');
  check.type = 'checkbox';
  check.checked = checked;
  check.addEventListener('change', () => onChange(check.checked));
  label.append(
    check,
    el(
      'span',
      undefined,
      'Apply without review: small changes to tasks you named apply at once. Deletes and project moves are always shown first. This device only.',
    ),
  );
  return { node: label, check };
};

export const renderSetup = (
  root: HTMLElement,
  input: SetupInput,
  actions: SetupActions,
): void => {
  const keyStatus: Record<ProviderId, boolean> = { ...input.apiKeyStatus };
  const modelByProvider = new Map<ProviderId, string>();
  modelByProvider.set(input.settings.provider, input.settings.model);

  let selectedProvider: ProviderId = input.settings.provider;
  let customBaseUrl = input.settings.baseUrl;
  let isApplyWithoutReview = input.settings.isApplyWithoutReview;

  const draw = (): void => {
    root.replaceChildren();
    const cfg = getProvider(selectedProvider);
    const currentModel = modelByProvider.get(selectedProvider) ?? cfg.defaultModel;
    const hasKey = !!keyStatus[selectedProvider];

    const provider = providerField(selectedProvider, (next) => {
      selectedProvider = next;
      draw();
    });

    const url =
      selectedProvider === 'custom' ? baseUrlField(cfg, customBaseUrl) : undefined;
    url?.input.addEventListener('input', () => {
      customBaseUrl = url.input.value;
    });

    const error = el('p', 'error');
    error.setAttribute('role', 'alert');

    const key = keyField(cfg, hasKey, () => {
      actions
        .clearKey(selectedProvider)
        .then(() => {
          keyStatus[selectedProvider] = false;
          draw();
        })
        .catch((e: unknown) => {
          error.textContent = e instanceof Error ? e.message : String(e);
        });
    });

    const model = modelField(cfg, currentModel, (next) => {
      modelByProvider.set(selectedProvider, next);
    });

    const review = reviewField(isApplyWithoutReview, (next) => {
      isApplyWithoutReview = next;
    });

    const save = (): void => {
      const enteredKey = key.key.value.trim();
      if (cfg.requiresApiKey && !hasKey && !enteredKey) {
        error.textContent = 'Enter your API key.';
        return;
      }
      const modelId = model.getModel();
      if (!modelId) {
        error.textContent = 'Enter a model ID.';
        return;
      }
      const nextBaseUrl = url ? url.input.value.trim() : customBaseUrl;
      if (selectedProvider === 'custom') {
        try {
          resolveEndpoint('custom', modelId, nextBaseUrl);
        } catch (e) {
          error.textContent = e instanceof Error ? e.message : String(e);
          return;
        }
      }
      const settings: Settings = {
        provider: selectedProvider,
        model: modelId,
        baseUrl: nextBaseUrl,
        isApplyWithoutReview: review.check.checked,
        isNoticeAccepted: true,
      };
      actions.save(enteredKey, settings).catch((e: unknown) => {
        error.textContent = e instanceof Error ? e.message : String(e);
      });
    };

    const footer = el('footer');
    if (!input.isFirstRun) footer.append(button('Cancel', actions.close));
    footer.append(button(input.isFirstRun ? 'Turn on' : 'Save', save, 'btn-primary'));

    root.append(
      notice(cfg, actions),
      provider,
      ...(url ? [url.node] : []),
      key.node,
      model.node,
      review.node,
      error,
      footer,
    );
  };

  draw();
};
