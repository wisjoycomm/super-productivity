import { TestBed, fakeAsync, tick } from '@angular/core/testing';
import { Action } from '@ngrx/store';
import { MockStore, provideMockStore } from '@ngrx/store/testing';
import { BehaviorSubject, Subject } from 'rxjs';
import { DataInitStateService } from '../../core/data-init/data-init-state.service';
import { DateService } from '../../core/date/date.service';
import { SnackService } from '../../core/snack/snack.service';
import { SyncTriggerService } from '../../imex/sync/sync-trigger.service';
import { HydrationStateService } from '../../op-log/apply/hydration-state.service';
import { LOCAL_ACTIONS } from '../../util/local-actions.token';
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
import { DEFAULT_TASK, Task, TaskWithReminder } from '../tasks/task.model';
import { TaskService } from '../tasks/task.service';
import { selectTodayTaskIds } from '../work-context/store/work-context.selectors';
import {
  LITE_COMPANION_BRIDGE_URL,
  LITE_COMPANION_FETCH,
  LITE_COMPANION_IS_TAURI,
  LiteCompanionFetchFn,
  LiteCompanionService,
} from './lite-companion.service';

describe('LiteCompanionService', () => {
  let service: LiteCompanionService;
  let store: MockStore;
  let isLoaded$: BehaviorSubject<boolean>;
  let localActions$: Subject<Action>;
  let taskServiceSpy: jasmine.SpyObj<TaskService>;
  let snackServiceSpy: jasmine.SpyObj<SnackService>;
  let fetchCalls: { url: string; init?: RequestInit }[];
  let inboxItems: { id: string; title: string; source: string; created_at: string }[];
  let queuedCommands: { action: string }[];

  const createTask = (overrides: Partial<Task> = {}): Task => ({
    ...DEFAULT_TASK,
    id: 't1',
    title: 'Sample task',
    projectId: 'p1',
    timeEstimate: 1_800_000,
    timeSpent: 600_000,
    ...overrides,
  });

  const setup = (isTauri: boolean): void => {
    isLoaded$ = new BehaviorSubject<boolean>(true);
    localActions$ = new Subject<Action>();
    fetchCalls = [];
    inboxItems = [];
    queuedCommands = [];

    taskServiceSpy = jasmine.createSpyObj<TaskService>('TaskService', [
      'add',
      'pauseCurrent',
      'setCurrentId',
      'startFirstStartable',
      'setDone',
    ]);
    snackServiceSpy = jasmine.createSpyObj<SnackService>('SnackService', ['open']);

    const mockFetch: LiteCompanionFetchFn = async (url: string, init?: RequestInit) => {
      fetchCalls.push({ url, init });
      if (url.endsWith('/inbox')) {
        return new Response(JSON.stringify({ items: inboxItems }), { status: 200 });
      }
      if (url.endsWith('/commands')) {
        const drained = [...queuedCommands];
        queuedCommands = [];
        return new Response(JSON.stringify({ commands: drained }), { status: 200 });
      }
      return new Response(JSON.stringify({ ok: true }), { status: 200 });
    };

    TestBed.configureTestingModule({
      providers: [
        LiteCompanionService,
        provideMockStore({
          selectors: [
            { selector: selectCurrentTask, value: null },
            { selector: selectIsRunning, value: false },
            { selector: selectAllTasksWithReminder, value: [] },
            { selector: selectTodayTaskIds, value: [] },
            { selector: selectAllTasks, value: [] },
          ],
        }),
        {
          provide: DataInitStateService,
          useValue: { isAllDataLoadedInitially$: isLoaded$ },
        },
        { provide: DateService, useValue: { todayStr: () => '2026-12-08' } },
        { provide: TaskService, useValue: taskServiceSpy },
        { provide: SnackService, useValue: snackServiceSpy },
        { provide: LOCAL_ACTIONS, useValue: localActions$ },
        { provide: HydrationStateService, useValue: { isInSyncWindow: () => false } },
        { provide: SyncTriggerService, useValue: { isInitialSyncDoneSync: () => true } },
        { provide: LITE_COMPANION_IS_TAURI, useValue: isTauri },
        { provide: LITE_COMPANION_BRIDGE_URL, useValue: 'http://127.0.0.1:24242' },
        { provide: LITE_COMPANION_FETCH, useValue: mockFetch },
      ],
    });

    store = TestBed.inject(MockStore);
    service = TestBed.inject(LiteCompanionService);
  };

  afterEach(() => {
    TestBed.resetTestingModule();
  });

  it('does nothing outside Tauri runtime', fakeAsync(() => {
    setup(false);
    service.start();
    tick(1000);
    expect(fetchCalls.length).toBe(0);
    expect(taskServiceSpy.add).not.toHaveBeenCalled();
  }));

  it('imports pending Telegram inbox items and acknowledges them', async () => {
    setup(true);
    inboxItems = [
      {
        id: 'inb-1',
        title: 'Buy coffee',
        source: 'telegram',
        created_at: '2026-12-08T10:00:00Z',
      },
    ];

    service.start();
    await new Promise((resolve) => setTimeout(resolve, 25));

    expect(taskServiceSpy.add).toHaveBeenCalledWith('Buy coffee', false, {
      dueDay: '2026-12-08',
    });
    const ackCall = fetchCalls.find((c) => c.url.endsWith('/inbox/ack'));
    expect(ackCall).toBeDefined();
    expect(ackCall?.init?.body).toBe(JSON.stringify({ ids: ['inb-1'] }));
    expect(snackServiceSpy.open).toHaveBeenCalled();
  });

  it('pushes snapshot with tracking, focus, today tasks, and reminders', fakeAsync(() => {
    setup(true);
    const current = createTask({
      id: 't1',
      title: 'Deep work',
      remindAt: 1_796_742_000_000,
    }) as TaskWithReminder;

    store.overrideSelector(selectCurrentTask, current);
    store.overrideSelector(selectIsRunning, true);
    store.overrideSelector(selectAllTasksWithReminder, [current]);
    store.overrideSelector(selectTodayTaskIds, ['t1']);
    store.overrideSelector(selectAllTasks, [current]);
    store.refreshState();

    service.start();
    tick(400);

    const snapshotCall = fetchCalls.find((c) => c.url.endsWith('/snapshot'));
    expect(snapshotCall).toBeDefined();
    const parsed = JSON.parse(snapshotCall?.init?.body as string);
    expect(parsed.isTracking).toBe(true);
    expect(parsed.currentTaskTitle).toBe('Deep work');
    expect(parsed.currentTaskTimeSpentMs).toBe(600_000);
    expect(parsed.isFocusActive).toBe(true);
    expect(parsed.todayTasks.length).toBe(1);
    expect(parsed.todayTasks[0].estimateMin).toBe(30);
    expect(parsed.todayTasks[0].spentMin).toBe(10);
    expect(parsed.reminders).toEqual([
      { id: 't1', title: 'Deep work', remindAtMs: 1_796_742_000_000 },
    ]);
  }));

  it('posts notifications on focus session and break completion', fakeAsync(() => {
    setup(true);
    service.start();
    tick(400);

    localActions$.next(completeFocusSession({}));
    tick(0);
    localActions$.next(completeBreak({}));
    tick(0);

    const notifyCalls = fetchCalls.filter((c) => c.url.endsWith('/notify'));
    expect(notifyCalls.length).toBe(2);
    expect(JSON.parse(notifyCalls[0].init?.body as string).title).toContain('Focus');
    expect(JSON.parse(notifyCalls[1].init?.body as string).title).toContain('Break');
  }));

  it('executes overlay togglePlay and markCurrentDone commands', async () => {
    setup(true);
    const current = createTask({ id: 't1', title: 'Deep work' });
    store.overrideSelector(selectCurrentTask, current);
    store.refreshState();

    service.start();
    await new Promise((resolve) => setTimeout(resolve, 350));

    queuedCommands = [{ action: 'togglePlay' }, { action: 'markCurrentDone' }];
    await new Promise((resolve) => setTimeout(resolve, 1550));

    expect(taskServiceSpy.pauseCurrent).toHaveBeenCalledTimes(1);
    expect(taskServiceSpy.setDone).toHaveBeenCalledWith('t1');
  });
});
