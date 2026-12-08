import { DestroyRef, inject, Injectable, InjectionToken } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { ofType } from '@ngrx/effects';
import { Store } from '@ngrx/store';
import {
  combineLatest,
  debounceTime,
  EMPTY,
  exhaustMap,
  filter,
  from,
  fromEvent,
  interval,
  merge,
  startWith,
  switchMap,
  take,
} from 'rxjs';
import { catchError } from 'rxjs/operators';
import { DataInitStateService } from '../../core/data-init/data-init-state.service';
import { DateService } from '../../core/date/date.service';
import { SnackService } from '../../core/snack/snack.service';
import { LOCAL_ACTIONS } from '../../util/local-actions.token';
import { skipDuringSyncWindow } from '../../util/skip-during-sync-window.operator';
import {
  completeBreak,
  completeFocusSession,
} from '../focus-mode/store/focus-mode.actions';
import { selectIsRunning } from '../focus-mode/store/focus-mode.selectors';
import {
  selectAllTasks,
  selectAllTasksWithReminder,
  selectCurrentTask,
} from '../tasks/store/task.selectors';
import { Task } from '../tasks/task.model';
import { TaskService } from '../tasks/task.service';
import { selectTodayTaskIds } from '../work-context/store/work-context.selectors';

export const DEFAULT_LITE_COMPANION_BRIDGE_URL = 'http://127.0.0.1:24242';
const INBOX_POLL_INTERVAL_MS = 10_000;
const COMMAND_POLL_INTERVAL_MS = 1_500;
const MAX_TODAY_SUMMARY_TASKS = 50;

export const isTauriRuntime = (): boolean =>
  typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

export const LITE_COMPANION_IS_TAURI = new InjectionToken<boolean>(
  'LITE_COMPANION_IS_TAURI',
  {
    providedIn: 'root',
    factory: () => isTauriRuntime(),
  },
);

export const LITE_COMPANION_BRIDGE_URL = new InjectionToken<string>(
  'LITE_COMPANION_BRIDGE_URL',
  {
    providedIn: 'root',
    factory: () => DEFAULT_LITE_COMPANION_BRIDGE_URL,
  },
);

export type LiteCompanionFetchFn = (
  input: string,
  init?: RequestInit,
) => Promise<Response>;

export const LITE_COMPANION_FETCH = new InjectionToken<LiteCompanionFetchFn>(
  'LITE_COMPANION_FETCH',
  {
    providedIn: 'root',
    factory: () => (input: string, init?: RequestInit) => fetch(input, init),
  },
);

export interface LiteInboxItem {
  id: string;
  title: string;
  source: string;
  created_at: string;
}

export interface LiteUiCommand {
  action: 'togglePlay' | 'markCurrentDone' | string;
}

export interface LiteSnapshotPayload {
  isTracking: boolean;
  currentTaskTitle: string | null;
  currentTaskTimeSpentMs: number;
  isFocusActive: boolean;
  todayTasks: {
    id: string;
    title: string;
    isDone: boolean;
    estimateMin: number;
    spentMin: number;
  }[];
  reminders: {
    id: string;
    title: string;
    remindAtMs: number;
  }[];
}

@Injectable({ providedIn: 'root' })
export class LiteCompanionService {
  private readonly _store = inject(Store);
  private readonly _destroyRef = inject(DestroyRef);
  private readonly _taskService = inject(TaskService);
  private readonly _dateService = inject(DateService);
  private readonly _snackService = inject(SnackService);
  private readonly _dataInitStateService = inject(DataInitStateService);
  private readonly _localActions$ = inject(LOCAL_ACTIONS);
  private readonly _isTauri = inject(LITE_COMPANION_IS_TAURI);
  private readonly _bridgeUrl = inject(LITE_COMPANION_BRIDGE_URL);
  private readonly _fetchFn = inject(LITE_COMPANION_FETCH);

  private _isStarted = false;
  private _latestCurrentTaskId: string | null = null;
  private _lastTrackedTaskId: string | null = null;
  private _latestCurrentTaskTitle: string | null = null;
  // Created as a field so skipDuringSyncWindow() runs inside the DI injection context.
  private readonly _snapshot$ = combineLatest([
    this._store.select(selectCurrentTask),
    this._store.select(selectIsRunning),
    this._store.select(selectAllTasksWithReminder),
    this._store.select(selectTodayTaskIds),
    this._store.select(selectAllTasks),
  ]).pipe(skipDuringSyncWindow(), debounceTime(300));

  start(): void {
    if (!this._isTauri || this._isStarted) {
      return;
    }
    this._isStarted = true;

    this._dataInitStateService.isAllDataLoadedInitially$
      .pipe(filter(Boolean), take(1), takeUntilDestroyed(this._destroyRef))
      .subscribe(() => {
        this._startSnapshotSync();
        this._startInboxSync();
        this._startCommandSync();
        this._startFocusNotifications();
      });
  }

  private _startSnapshotSync(): void {
    this._snapshot$
      .pipe(
        switchMap(([currentTask, isFocusActive, reminderTasks, todayIds, allTasks]) => {
          this._latestCurrentTaskId = currentTask?.id ?? null;
          if (currentTask?.id) {
            this._lastTrackedTaskId = currentTask.id;
          }
          this._latestCurrentTaskTitle = currentTask?.title ?? null;
          const payload = this._buildSnapshot(
            currentTask,
            isFocusActive,
            reminderTasks,
            todayIds,
            allTasks,
          );
          return from(this._postJson('/snapshot', payload)).pipe(catchError(() => EMPTY));
        }),
        takeUntilDestroyed(this._destroyRef),
      )
      .subscribe();
  }

  private _startInboxSync(): void {
    const visibility$ =
      typeof document !== 'undefined'
        ? fromEvent(document, 'visibilitychange').pipe(
            filter(() => document.visibilityState === 'visible'),
          )
        : EMPTY;

    merge(
      interval(INBOX_POLL_INTERVAL_MS).pipe(
        filter(
          () => typeof document === 'undefined' || document.visibilityState === 'visible',
        ),
      ),
      visibility$,
    )
      .pipe(
        startWith(0),
        exhaustMap(() => from(this._pullInbox()).pipe(catchError(() => EMPTY))),
        takeUntilDestroyed(this._destroyRef),
      )
      .subscribe();
  }

  private _startCommandSync(): void {
    interval(COMMAND_POLL_INTERVAL_MS)
      .pipe(
        exhaustMap(() => from(this._pollCommands()).pipe(catchError(() => EMPTY))),
        takeUntilDestroyed(this._destroyRef),
      )
      .subscribe();
  }

  private _startFocusNotifications(): void {
    this._localActions$
      .pipe(
        ofType(completeFocusSession, completeBreak),
        switchMap((action) => {
          const isFocus = action.type === completeFocusSession.type;
          const title = isFocus ? '🎯 Focus session completed' : '☕ Break finished';
          const body = isFocus
            ? this._latestCurrentTaskTitle || 'Great job!'
            : 'Ready to focus again.';
          return from(this._postJson('/notify', { title, body, telegram: true })).pipe(
            catchError(() => EMPTY),
          );
        }),
        takeUntilDestroyed(this._destroyRef),
      )
      .subscribe();
  }

  private _buildSnapshot(
    currentTask: Task | null,
    isFocusActive: boolean,
    reminderTasks: Task[],
    todayIds: string[],
    allTasks: Task[],
  ): LiteSnapshotPayload {
    const byId = new Map<string, Task>();
    for (const t of allTasks) {
      byId.set(t.id, t);
    }

    const todayTasks = todayIds
      .slice(0, MAX_TODAY_SUMMARY_TASKS)
      .map((id) => byId.get(id))
      .filter((t): t is Task => !!t)
      .map((t) => ({
        id: t.id,
        title: t.title,
        isDone: t.isDone,
        estimateMin: Math.round((t.timeEstimate || 0) / 60000),
        spentMin: Math.round((t.timeSpent || 0) / 60000),
      }));

    const reminders = reminderTasks
      .filter((t) => typeof t.remindAt === 'number' && !t.isDone)
      .map((t) => ({
        id: t.id,
        title: t.title,
        remindAtMs: t.remindAt as number,
      }));

    return {
      isTracking: !!currentTask,
      currentTaskTitle: currentTask?.title ?? null,
      currentTaskTimeSpentMs: currentTask?.timeSpent ?? 0,
      isFocusActive,
      todayTasks,
      reminders,
    };
  }

  private async _pollCommands(): Promise<void> {
    const res = await this._fetchFn(`${this._bridgeUrl}/commands`);
    if (!res.ok) {
      return;
    }
    const data = (await res.json()) as { commands?: LiteUiCommand[] };
    const commands = Array.isArray(data?.commands) ? data.commands : [];
    for (const cmd of commands) {
      if (cmd?.action === 'togglePlay') {
        if (this._latestCurrentTaskId) {
          this._taskService.pauseCurrent();
        } else if (this._lastTrackedTaskId) {
          this._taskService.setCurrentId(this._lastTrackedTaskId);
        } else {
          this._taskService.startFirstStartable();
        }
      } else if (cmd?.action === 'markCurrentDone' && this._latestCurrentTaskId) {
        this._taskService.setDone(this._latestCurrentTaskId);
      }
    }
  }

  private async _pullInbox(): Promise<void> {
    const res = await this._fetchFn(`${this._bridgeUrl}/inbox`);
    if (!res.ok) {
      return;
    }
    const data = (await res.json()) as { items?: LiteInboxItem[] };
    const items = Array.isArray(data?.items) ? data.items : [];
    if (items.length === 0) {
      return;
    }

    const todayStr = this._dateService.todayStr();
    const importedIds: string[] = [];
    for (const item of items) {
      if (item && typeof item.id === 'string' && typeof item.title === 'string') {
        this._taskService.add(item.title, false, { dueDay: todayStr });
        importedIds.push(item.id);
      }
    }

    if (importedIds.length > 0) {
      await this._postJson('/inbox/ack', { ids: importedIds });
      this._snackService.open({
        type: 'SUCCESS',
        isSkipTranslate: true,
        msg: `Imported ${importedIds.length} task(s) from Telegram`,
      });
    }
  }

  private async _postJson(path: string, body: unknown): Promise<void> {
    const headers = new Headers();
    headers.set('Content-Type', 'application/json');
    await this._fetchFn(`${this._bridgeUrl}${path}`, {
      method: 'POST',
      headers,
      body: JSON.stringify(body),
    });
  }
}
