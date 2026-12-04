import { API_BASE } from '@/constants';
import { eventService } from '@/services/EventService';
import {
  useNotificationLiveStore,
  useNotificationStore,
  type AddNotificationInput,
  type LiveStage,
  type LiveStageKey,
  type LiveStatus,
} from '@/store/notificationStore';

const POLL_INTERVAL_MS = 12_000;
// PRAGMA quick_check runs on every health request; it does not need the same
// cadence as the lightweight job/watcher snapshots.
const HEALTH_INTERVAL_MS = 60_000;
const MAX_NOTIFICATIONS_PER_POLL = 5;
const RECENT_COMPLETION_MS = 10 * 60_000;

const STAGE_ORDER: LiveStageKey[] = ['thumbnail', 'vision', 'face', 'ocr', 'caption'];

const STAGE_LABELS: Record<LiveStageKey, string> = {
  thumbnail: 'Thumbnails',
  vision: 'Vision Indexing (SigLIP)',
  face: 'Face Detection',
  ocr: 'Text Extraction (OCR)',
  caption: 'AI Captioning (on demand)',
};

interface BackgroundJob {
  id: number;
  job_type: string;
  title: string;
  status: string;
  current_stage: string | null;
  progress_pct: number;
  total_items: number;
  processed_items: number;
  attempt_count: number;
  last_error: string | null;
  updated_at: string | null;
}

interface JobsSnapshot {
  jobs: BackgroundJob[];
  isWorkerPaused: boolean;
  isWorkerProcessing: boolean;
  pauseReason: string | null;
  pausedStages: string[];
}

interface StageProgress {
  processed: number;
  total: number;
  progress: number;
}

interface CaptionProgress extends StageProgress {
  pending: number;
  processing: number;
  failed: number;
  completed: number;
}

interface BackgroundSnapshot {
  isProcessing: boolean;
  paused: boolean;
  pauseReason: string | null;
  pausedStages: string[];
  thumbnail: StageProgress | null;
  vision: StageProgress | null;
  face: StageProgress | null;
  ocr: StageProgress | null;
  caption: CaptionProgress | null;
}

interface HealthSnapshot {
  integrityStatus: string;
  missingCount: number;
  brokenPathsCount: number;
}

interface WatcherSnapshot {
  isScanning: boolean;
  lastScanImported: number;
  lastScanSkipped: number;
  lastScanFailed: number;
  lastScanManual: boolean;
  lastScanFinishedMs: number;
}

interface WorkerControls {
  paused: boolean;
  pauseReason: string | null;
  pausedStages: string[];
}

interface ProducerState {
  /** Background job id -> "status:attempt" of the last observed row. */
  jobs: Map<number, string>;
  jobsSeenOnce: boolean;
  lastJobsSnapshot: JobsSnapshot | null;
  lastWatcher: WatcherSnapshot | null;
  lastBackground: BackgroundSnapshot | null;

  healthSignature: string | null;
  healthUnhealthy: boolean | null;
  healthTransition: number;
  lastHealthFetch: number;

  watcherFinishedMs: number | null;

  captionCompleted: number | null;

  workerSignature: string | null;
  workerPaused: boolean;
  workerTransition: number;
  pausedStages: Set<string>;
}

function num(value: unknown, fallback = 0): number {
  return typeof value === 'number' && Number.isFinite(value) ? value : fallback;
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function toStringArray(value: unknown): string[] {
  return Array.isArray(value)
    ? value.filter((item): item is string => typeof item === 'string')
    : [];
}

function truncate(value: string, max = 180): string {
  if (value.length <= max) return value;
  return `${value.slice(0, max - 1)}…`;
}

function plural(count: number, singular: string, pluralForm = `${singular}s`): string {
  return count === 1 ? singular : pluralForm;
}

async function fetchJson(path: string): Promise<unknown> {
  const response = await fetch(`${API_BASE}${path}`, {
    headers: { Accept: 'application/json' },
  });
  if (!response.ok) throw new Error(`HTTP ${response.status} for ${path}`);
  return response.json();
}

function normalizeJob(value: unknown): BackgroundJob | null {
  if (!value || typeof value !== 'object') return null;
  const record = value as Record<string, unknown>;
  const id = Number(record.id);
  if (!Number.isFinite(id)) return null;

  return {
    id,
    job_type: typeof record.job_type === 'string' ? record.job_type : 'job',
    title: typeof record.title === 'string' ? record.title : '',
    status: typeof record.status === 'string' ? record.status : 'unknown',
    current_stage: typeof record.current_stage === 'string' ? record.current_stage : null,
    progress_pct: clamp(num(record.progress_pct), 0, 100),
    total_items: Math.max(0, num(record.total_items)),
    processed_items: Math.max(0, num(record.processed_items)),
    attempt_count: Math.max(0, num(record.attempt_count)),
    last_error: typeof record.last_error === 'string' ? record.last_error : null,
    updated_at: typeof record.updated_at === 'string' ? record.updated_at : null,
  };
}

function normalizeJobs(value: unknown): JobsSnapshot | null {
  if (!value || typeof value !== 'object') return null;
  const record = value as Record<string, unknown>;
  if (!Array.isArray(record.jobs)) return null;

  return {
    jobs: record.jobs
      .map(normalizeJob)
      .filter((job): job is BackgroundJob => job !== null),
    isWorkerPaused: Boolean(record.is_worker_paused),
    isWorkerProcessing: Boolean(record.is_worker_processing),
    pauseReason:
      typeof record.pause_reason === 'string' && record.pause_reason
        ? record.pause_reason
        : null,
    pausedStages: toStringArray(record.paused_stages),
  };
}

function normalizeStage(value: unknown): StageProgress | null {
  if (!value || typeof value !== 'object') return null;
  const record = value as Record<string, unknown>;
  if (!('processed' in record) && !('total' in record) && !('progress' in record)) {
    return null;
  }

  const total = Math.max(0, num(record.total));
  const processed = Math.max(0, num(record.processed));
  const progress =
    typeof record.progress === 'number'
      ? record.progress
      : total > 0
        ? (processed / total) * 100
        : 0;

  return { processed, total, progress: clamp(progress, 0, 100) };
}

function normalizeCaption(value: unknown): CaptionProgress | null {
  const stage = normalizeStage(value);
  if (!stage) return null;
  const record = value as Record<string, unknown>;

  return {
    ...stage,
    pending: Math.max(0, num(record.pending)),
    processing: Math.max(0, num(record.processing)),
    failed: Math.max(0, num(record.failed)),
    completed: Math.max(0, num(record.completed, stage.processed)),
  };
}

function normalizeBackground(value: unknown): BackgroundSnapshot | null {
  if (!value || typeof value !== 'object') return null;
  const record = value as Record<string, unknown>;
  if (!('is_processing' in record) && !('thumbnail' in record) && !('ai_caption' in record)) {
    return null;
  }

  return {
    isProcessing: Boolean(record.is_processing),
    paused: Boolean(record.paused),
    pauseReason:
      typeof record.pause_reason === 'string' && record.pause_reason
        ? record.pause_reason
        : null,
    pausedStages: toStringArray(record.paused_stages),
    thumbnail: normalizeStage(record.thumbnail),
    vision: normalizeStage(record.clip),
    face: normalizeStage(record.face),
    ocr: normalizeStage(record.ocr),
    // `gemma` is the legacy name for the same ai_summary counter.
    caption: normalizeCaption(record.ai_caption) ?? normalizeCaption(record.gemma),
  };
}

function normalizeHealth(value: unknown): HealthSnapshot | null {
  if (!value || typeof value !== 'object') return null;
  const record = value as Record<string, unknown>;
  if (!('integrity_status' in record) && !('missing_count' in record)) return null;

  const missingCount = Math.max(0, num(record.missing_count));
  return {
    integrityStatus:
      typeof record.integrity_status === 'string' ? record.integrity_status : 'unknown',
    missingCount,
    brokenPathsCount: Math.max(0, num(record.broken_paths_count, missingCount)),
  };
}

function normalizeWatcher(value: unknown): WatcherSnapshot | null {
  if (!value || typeof value !== 'object') return null;
  const record = value as Record<string, unknown>;
  if (typeof record.is_scanning !== 'boolean' && typeof record.last_scan_finished_ms !== 'number') {
    return null;
  }

  return {
    isScanning: Boolean(record.is_scanning),
    lastScanImported: Math.max(0, num(record.last_scan_imported)),
    lastScanSkipped: Math.max(0, num(record.last_scan_skipped)),
    lastScanFailed: Math.max(0, num(record.last_scan_failed)),
    lastScanManual: Boolean(record.last_scan_manual),
    lastScanFinishedMs: Math.max(0, num(record.last_scan_finished_ms)),
  };
}

function parseBackendTimestamp(value: string | null): number | null {
  if (!value) return null;
  const normalized = value.includes('T') ? value : value.replace(' ', 'T');
  const withZone = /[zZ]|[+-]\d{2}:?\d{2}$/.test(normalized) ? normalized : `${normalized}Z`;
  const parsed = Date.parse(withZone);
  return Number.isFinite(parsed) ? parsed : null;
}

function isRecent(value: string | null, windowMs: number): boolean {
  const parsed = parseBackendTimestamp(value);
  if (parsed === null) return false;
  const now = Date.now();
  // Tolerate a small clock skew between the backend and the webview.
  return now - parsed <= windowMs && parsed - now <= 60_000;
}

function jobLabel(job: BackgroundJob): string {
  const title = job.title.trim();
  return title || job.job_type.replace(/_/g, ' ');
}

const BATCH_JOB_TYPES = new Set([
  'thumbnail_backfill',
  'video_export',
  'model_download',
  'lan_push',
]);

function isBatchJob(job: BackgroundJob): boolean {
  return BATCH_JOB_TYPES.has(job.job_type) || job.total_items > 1;
}

function jobStateKey(job: BackgroundJob): string {
  return `${job.status}:${job.attempt_count}`;
}

// `updated_at` keeps a genuine retry/failure cycle distinct from the first
// failure, while repeated polls of the same row produce the same key.
function jobDedupeKey(job: BackgroundJob): string {
  return `job:${job.id}:${job.status}:${job.attempt_count}:${job.updated_at ?? ''}`;
}

function publish(input: AddNotificationInput): void {
  useNotificationStore.getState().add(input);
}

function stageKeyForStage(stage: string | null): LiveStageKey | null {
  switch ((stage ?? '').trim().toLowerCase()) {
    case 'siglip':
    case 'embedding':
    case 'embeddings':
      return 'vision';
    case 'face':
    case 'faces':
    case 'face_detection':
    case 'face_id':
      return 'face';
    case 'ocr':
    case 'ocr_bbox':
    case 'rapid_ocr':
      return 'ocr';
    case 'vision':
    case 'gemma':
    case 'summary':
    case 'florence2':
    case 'caption':
    case 'captions':
      return 'caption';
    case 'thumbnail':
    case 'thumbnails':
    case 'thumbnail_backfill':
      return 'thumbnail';
    default:
      return null;
  }
}

function stageKeyForJobType(jobType: string): LiveStageKey | null {
  const type = jobType.trim().toLowerCase();
  if (type === 'thumbnail_backfill') return 'thumbnail';
  if (type === 'ai_caption') return 'caption';
  return null;
}

function pausedStageLabel(stage: string): string {
  const key = stageKeyForStage(stage);
  return key ? STAGE_LABELS[key] : stage.replace(/_/g, ' ');
}

function stageFor(background: BackgroundSnapshot, key: LiveStageKey): StageProgress | null {
  switch (key) {
    case 'thumbnail':
      return background.thumbnail;
    case 'vision':
      return background.vision;
    case 'face':
      return background.face;
    case 'ocr':
      return background.ocr;
    case 'caption':
      return background.caption;
    default:
      return null;
  }
}

function buildLiveStatus(
  background: BackgroundSnapshot | null,
  jobsSnapshot: JobsSnapshot | null,
  watcher: WatcherSnapshot | null
): LiveStatus {
  const jobs = jobsSnapshot?.jobs ?? [];
  const processingJobs = jobs.filter((job) => job.status === 'processing');
  const active = new Set<LiveStageKey>();

  for (const job of processingJobs) {
    const key = stageKeyForStage(job.current_stage) ?? stageKeyForJobType(job.job_type);
    if (key) active.add(key);
  }

  if (
    background?.caption &&
    (background.caption.pending > 0 || background.caption.processing > 0)
  ) {
    active.add('caption');
  }

  const isProcessing =
    background?.isProcessing ?? jobsSnapshot?.isWorkerProcessing ?? processingJobs.length > 0;

  if (active.size === 0 && isProcessing && background) {
    // The jobs endpoint can fail while the utilities snapshot still works.
    // Fall back to derived completion counts, but only show stages with work.
    for (const key of ['thumbnail', 'vision', 'face', 'ocr'] as LiveStageKey[]) {
      const stage = stageFor(background, key);
      if (stage && stage.total > 0 && stage.progress < 100) active.add(key);
    }
  }

  const stages: LiveStage[] = [];
  for (const key of STAGE_ORDER) {
    if (!active.has(key)) continue;

    if (key === 'caption' && background?.caption) {
      const caption = background.caption;
      const detail = [
        caption.pending > 0 ? `${caption.pending} queued` : '',
        caption.processing > 0 ? `${caption.processing} processing` : '',
      ]
        .filter(Boolean)
        .join(' · ');

      stages.push({
        key,
        label: STAGE_LABELS[key],
        // `completed` counts caption jobs, `processed` counts captioned photos
        // library-wide; the larger value is the truthful progress figure.
        processed: Math.max(caption.processed, caption.completed),
        total: Math.max(caption.total, 1),
        progress: clamp(caption.progress, 0, 100),
        ...(detail ? { detail } : {}),
      });
      continue;
    }

    const stage = key !== 'caption' && background ? stageFor(background, key) : null;
    if (stage) {
      stages.push({
        key,
        label: STAGE_LABELS[key],
        processed: stage.processed,
        total: Math.max(stage.total, 1),
        progress: clamp(stage.progress, 0, 100),
      });
      continue;
    }

    // Last resort: the per-job progress from /jobs.
    const job = processingJobs.find(
      (candidate) =>
        (stageKeyForStage(candidate.current_stage) ??
          stageKeyForJobType(candidate.job_type)) === key
    );
    if (job) {
      stages.push({
        key,
        label: STAGE_LABELS[key],
        processed: job.processed_items,
        total: Math.max(job.total_items, 1),
        progress: clamp(job.progress_pct, 0, 100),
      });
    }
  }

  const pausedStages = [
    ...new Set(
      (background?.pausedStages ?? jobsSnapshot?.pausedStages ?? [])
        .map((stage) => stage.trim().toLowerCase())
        .filter(Boolean)
    ),
  ].sort();

  return {
    scanning: Boolean(watcher?.isScanning),
    paused: background?.paused ?? jobsSnapshot?.isWorkerPaused ?? false,
    pauseReason: background?.pauseReason ?? jobsSnapshot?.pauseReason ?? null,
    pausedStages,
    stages,
  };
}

function processJobs(snapshot: JobsSnapshot, state: ProducerState): void {
  const firstObservation = !state.jobsSeenOnce;
  const nextStates = new Map<number, string>();
  const firstPollFailures: BackgroundJob[] = [];
  const firstPollCompletions: BackgroundJob[] = [];
  let emitted = 0;

  const emitFailure = (job: BackgroundJob): void => {
    if (emitted >= MAX_NOTIFICATIONS_PER_POLL) return;
    emitted += 1;
    publish({
      type: 'error',
      title: `Job failed: ${jobLabel(job)}`,
      message: truncate(
        job.last_error?.trim() ||
          'The job stopped before finishing. Open Utilities to inspect and retry it.'
      ),
      dedupeKey: jobDedupeKey(job),
    });
  };

  const emitCompletion = (job: BackgroundJob): void => {
    if (emitted >= MAX_NOTIFICATIONS_PER_POLL) return;
    emitted += 1;
    publish({
      type: 'success',
      title: `${jobLabel(job)} finished`,
      message:
        job.total_items > 1
          ? `${job.total_items} ${plural(job.total_items, 'item')} processed successfully.`
          : 'Finished successfully.',
      dedupeKey: jobDedupeKey(job),
    });
  };

  for (const job of snapshot.jobs) {
    const currentState = jobStateKey(job);
    nextStates.set(job.id, currentState);

    const previousState = state.jobs.get(job.id);
    if (previousState === currentState) continue;
    const isNew = previousState === undefined;

    if (job.status === 'failed') {
      if (isNew && firstObservation) firstPollFailures.push(job);
      else emitFailure(job);
      continue;
    }

    if (
      job.status === 'completed' &&
      isBatchJob(job) &&
      isRecent(job.updated_at, RECENT_COMPLETION_MS)
    ) {
      if (isNew && firstObservation) firstPollCompletions.push(job);
      else emitCompletion(job);
    }
  }

  state.jobs = nextStates;
  state.jobsSeenOnce = true;

  if (!firstObservation) return;

  // First poll: surface the newest failures and recent completions once. The
  // persisted store dedupe keys keep them from returning after a reload.
  for (const job of firstPollFailures.slice(0, MAX_NOTIFICATIONS_PER_POLL)) {
    emitFailure(job);
  }
  for (const job of firstPollCompletions) {
    if (emitted >= MAX_NOTIFICATIONS_PER_POLL) break;
    emitCompletion(job);
  }
}

function processHealth(health: HealthSnapshot, state: ProducerState): void {
  const signature = `${health.integrityStatus}:${health.missingCount}:${health.brokenPathsCount}`;
  if (state.healthSignature === signature) return;

  const previouslyUnhealthy = state.healthUnhealthy;
  const unhealthy = health.integrityStatus !== 'ok' || health.missingCount > 0;

  state.healthSignature = signature;
  state.healthUnhealthy = unhealthy;
  state.healthTransition = Date.now();

  if (health.integrityStatus !== 'ok') {
    publish({
      type: 'error',
      title: 'Library database check failed',
      message: `Integrity check returned "${health.integrityStatus}". Back up your library before making changes.`,
      dedupeKey: `health:integrity:${signature}:${state.healthTransition}`,
    });
  }

  if (health.missingCount > 0) {
    const brokenSuffix =
      health.brokenPathsCount > 0 && health.brokenPathsCount !== health.missingCount
        ? ` ${health.brokenPathsCount} broken ${plural(health.brokenPathsCount, 'path')} were found.`
        : '';
    publish({
      type: 'warning',
      title: `${health.missingCount} missing ${plural(health.missingCount, 'file')}`,
      message: `Some originals can no longer be found on disk.${brokenSuffix} Open Library Health to relink or remove them.`,
      dedupeKey: `health:missing:${signature}:${state.healthTransition}`,
    });
  } else if (previouslyUnhealthy === true && !unhealthy) {
    publish({
      type: 'success',
      title: 'Library health restored',
      message: 'All tracked files are present and the database integrity check passed.',
      dedupeKey: `health:ok:${state.healthTransition}`,
    });
  }
}

function processWatcher(watcher: WatcherSnapshot, state: ProducerState): void {
  if (state.watcherFinishedMs === null) {
    state.watcherFinishedMs = watcher.lastScanFinishedMs;
    return;
  }
  if (watcher.lastScanFinishedMs <= state.watcherFinishedMs) return;

  state.watcherFinishedMs = watcher.lastScanFinishedMs;
  const imported = watcher.lastScanImported;
  const failed = watcher.lastScanFailed;
  const skipped = watcher.lastScanSkipped;

  if (failed > 0) {
    publish({
      type: 'warning',
      title: `Import finished with ${failed} failed ${plural(failed, 'file')}`,
      message: `${imported} imported, ${skipped} already up to date. Failed files are retried on the next scan.`,
      dedupeKey: `watcher:${watcher.lastScanFinishedMs}:failed:${failed}`,
    });
    return;
  }

  if (imported > 0) {
    publish({
      type: 'success',
      title: `Imported ${imported} new ${plural(imported, 'item')}`,
      message:
        skipped > 0
          ? `${skipped} ${plural(skipped, 'item')} were already up to date.`
          : 'Watched folders are up to date.',
      dedupeKey: `watcher:${watcher.lastScanFinishedMs}:imported:${imported}`,
    });
    return;
  }

  if (watcher.lastScanManual) {
    publish({
      type: 'info',
      title: 'Library scan finished',
      message: 'No new items were found in the watched folders.',
      dedupeKey: `watcher:${watcher.lastScanFinishedMs}:empty`,
    });
  }
}

function processBackground(background: BackgroundSnapshot, state: ProducerState): void {
  if (!background.caption) return;

  const completed = background.caption.completed;

  if (state.captionCompleted !== null && completed > state.captionCompleted) {
    const delta = completed - state.captionCompleted;
    publish({
      type: 'success',
      title: 'AI captioning completed',
      message: `${delta} ${plural(delta, 'photo')} captioned with vision + Florence-2.`,
      dedupeKey: `ai-caption:completed:${completed}`,
    });
  }

  state.captionCompleted = completed;
}

function processWorkerControls(controls: WorkerControls, state: ProducerState): void {
  const pausedStages = [
    ...new Set(
      controls.pausedStages.map((stage) => stage.trim().toLowerCase()).filter(Boolean)
    ),
  ].sort();
  const signature = `${controls.paused ? 'paused' : 'running'}|${
    controls.pauseReason ?? ''
  }|${pausedStages.join(',')}`;

  if (state.workerSignature === null) {
    state.workerSignature = signature;
    state.workerPaused = controls.paused;
    state.workerTransition = Date.now();
    state.pausedStages = new Set(pausedStages);
    if (controls.paused) publishPaused(controls, pausedStages, state.workerTransition);
    return;
  }

  if (signature === state.workerSignature) return;

  const wasPaused = state.workerPaused;
  state.workerSignature = signature;
  state.workerPaused = controls.paused;
  state.workerTransition = Date.now();

  if (controls.paused) {
    publishPaused(controls, pausedStages, state.workerTransition);
  } else if (wasPaused) {
    publish({
      type: 'info',
      title: 'Background processing resumed',
      message: 'Prism is analyzing your library again.',
      dedupeKey: `worker:resumed:${state.workerTransition}`,
    });
  }

  for (const stage of pausedStages) {
    if (state.pausedStages.has(stage)) continue;
    const label = pausedStageLabel(stage);
    publish({
      type: 'warning',
      title: `${label} paused`,
      message: `The ${label.toLowerCase()} stage is paused and will not process new items until it is resumed.`,
      dedupeKey: `worker:stage-paused:${stage}:${state.workerTransition}`,
    });
  }

  state.pausedStages = new Set(pausedStages);
}

function publishPaused(
  controls: WorkerControls,
  pausedStages: string[],
  transition: number
): void {
  const reason = controls.pauseReason?.trim() || 'Background processing is paused.';
  const stageSuffix =
    pausedStages.length > 0
      ? ` Paused stages: ${pausedStages.map(pausedStageLabel).join(', ')}.`
      : '';

  publish({
    type: 'warning',
    title: 'Background processing paused',
    message: `${reason.replace(/\.$/, '')}.${stageSuffix}`.trim(),
    dedupeKey: `worker:paused:${transition}`,
  });
}

/**
 * startNotificationMonitor - Polls the stable job/health/watcher endpoints and
 * turns state changes into durable notifications. SSE is subscribed to as a
 * latency bonus only; polling alone keeps the panel correct.
 *
 * Returns a cleanup function for the caller's useEffect.
 */
export function startNotificationMonitor(): () => void {
  let stopped = false;
  let inFlight = false;
  let pending = false;

  const state: ProducerState = {
    jobs: new Map(),
    jobsSeenOnce: false,
    lastJobsSnapshot: null,
    lastWatcher: null,
    lastBackground: null,
    healthSignature: null,
    healthUnhealthy: null,
    healthTransition: 0,
    lastHealthFetch: 0,
    watcherFinishedMs: null,
    captionCompleted: null,
    workerSignature: null,
    workerPaused: false,
    workerTransition: 0,
    pausedStages: new Set(),
  };

  const pushLive = (): void => {
    useNotificationLiveStore.getState().setLiveStatus(
      buildLiveStatus(state.lastBackground, state.lastJobsSnapshot, state.lastWatcher)
    );
  };

  const applySseBackground = (payload: unknown): void => {
    if (stopped) return;
    const background = normalizeBackground(payload);
    if (!background) return;
    state.lastBackground = background;
    processBackground(background, state);
    processWorkerControls(background, state);
    pushLive();
  };

  const pollOnce = async (): Promise<void> => {
    const healthDue =
      state.lastHealthFetch === 0 || Date.now() - state.lastHealthFetch >= HEALTH_INTERVAL_MS;

    const [jobsRaw, failedRaw, completedRaw, watcherRaw, backgroundRaw] = await Promise.all([
      fetchJson('/api/v1/jobs?limit=50').catch(() => null),
      // The main page sorts pending/processing first. These narrow queries keep
      // failures and completions visible even when the queue page is full.
      fetchJson('/api/v1/jobs?status=failed&limit=10').catch(() => null),
      fetchJson('/api/v1/jobs?status=completed&limit=10').catch(() => null),
      fetchJson('/api/v1/settings/watcher-status').catch(() => null),
      fetchJson('/api/v1/utilities/background-jobs/status').catch(() => null),
    ]);
    if (stopped) return;

    const jobsSnapshot = normalizeJobs(jobsRaw);
    if (jobsSnapshot) {
      const seenJobIds = new Set(jobsSnapshot.jobs.map((job) => job.id));
      for (const extra of [normalizeJobs(failedRaw), normalizeJobs(completedRaw)]) {
        if (!extra) continue;
        for (const job of extra.jobs) {
          if (seenJobIds.has(job.id)) continue;
          seenJobIds.add(job.id);
          jobsSnapshot.jobs.push(job);
        }
      }
      processJobs(jobsSnapshot, state);
      state.lastJobsSnapshot = jobsSnapshot;
    }

    const watcher = normalizeWatcher(watcherRaw);
    if (watcher) {
      processWatcher(watcher, state);
      state.lastWatcher = watcher;
    }

    const background = normalizeBackground(backgroundRaw);
    if (background) {
      processBackground(background, state);
      state.lastBackground = background;
    }

    const controls: WorkerControls | null = background
      ? {
          paused: background.paused,
          pauseReason: background.pauseReason,
          pausedStages: background.pausedStages,
        }
      : jobsSnapshot
        ? {
            paused: jobsSnapshot.isWorkerPaused,
            pauseReason: jobsSnapshot.pauseReason,
            pausedStages: jobsSnapshot.pausedStages,
          }
        : null;
    if (controls) processWorkerControls(controls, state);

    pushLive();

    if (healthDue) {
      state.lastHealthFetch = Date.now();
      const healthRaw = await fetchJson('/api/v1/library/health/status').catch(() => null);
      if (stopped) return;
      const health = normalizeHealth(healthRaw);
      if (health) processHealth(health, state);
    }
  };

  async function runPoll(force: boolean): Promise<void> {
    if (stopped) return;
    if (inFlight) {
      // A focus/SSE-triggered refresh should not be lost while a poll is slow.
      pending = true;
      return;
    }
    if (
      !force &&
      typeof document !== 'undefined' &&
      document.visibilityState === 'hidden'
    ) {
      return;
    }

    inFlight = true;
    try {
      await pollOnce();
    } catch (error) {
      if (!stopped) console.debug('[notifications] poll failed', error);
    } finally {
      inFlight = false;
      if (pending && !stopped) {
        pending = false;
        void runPoll(true);
      }
    }
  }

  const handleFocus = (): void => {
    void runPoll(true);
  };

  const handleVisibilityChange = (): void => {
    if (typeof document !== 'undefined' && document.visibilityState === 'visible') {
      void runPoll(true);
    }
  };

  const unsubscribers = [
    eventService.subscribe('background_job_status', (event) => {
      applySseBackground(event.data);
    }),
    eventService.subscribe('background_job_completed', () => {
      void runPoll(true);
    }),
    eventService.subscribe('reconnected', () => {
      void runPoll(true);
    }),
  ];

  if (typeof window !== 'undefined') {
    window.addEventListener('focus', handleFocus);
  }
  if (typeof document !== 'undefined') {
    document.addEventListener('visibilitychange', handleVisibilityChange);
  }

  void runPoll(true);
  const timer =
    typeof window !== 'undefined'
      ? window.setInterval(() => void runPoll(false), POLL_INTERVAL_MS)
      : null;

  return () => {
    stopped = true;
    if (timer !== null && typeof window !== 'undefined') window.clearInterval(timer);
    if (typeof window !== 'undefined') window.removeEventListener('focus', handleFocus);
    if (typeof document !== 'undefined') {
      document.removeEventListener('visibilitychange', handleVisibilityChange);
    }
    unsubscribers.forEach((unsubscribe) => unsubscribe());
  };
}
