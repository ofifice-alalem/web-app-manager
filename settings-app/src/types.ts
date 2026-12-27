export type Tab = 'setup' | 'cron' | 'cron-detail' | 'backups' | 'logs';
export type SimpleErrorKind = 'connection_refused' | 'http_status' | 'timeout';

export interface CommandStepForm {
  commandText: string;
  waitSeconds: number;
}

export interface ServiceEndpointForm {
  id: string;
  name: string;
  url: string;
  required: boolean;
  timeoutSeconds: number;
  startCommand: string;
  restartCommand: string;
  stopCommand: string;
}

export interface SimpleRuleForm {
  serviceId: string;
  errorKind: SimpleErrorKind;
  httpCodesText: string;
  steps: CommandStepForm[];
}

export interface LogEvent {
  id: number;
  eventType: string;
  ruleId: string | null;
  serviceId: string | null;
  triggerType: string;
  triggerDetails: string;
  status: string;
  attemptCount: number;
  webviewReloaded: boolean;
  startedAt: string;
  finishedAt: string | null;
}

export interface CommandExecution {
  id: number;
  executable: string;
  arguments: string;
  stdout: string;
  stderr: string;
  exitCode: number | null;
  status: string;
  durationMs: number;
  executedAt: string;
}

export interface CronJob {
  id: string;
  name: string;
  kind: 'backup' | 'command';
  enabled: boolean;
  scheduleTime: string;
  recurrence: 'daily' | 'weekly' | 'every6h' | 'hourly' | string;
  runIfMissedToday: boolean;
  containerName: string | null;
  backupDir: string | null;
  maxBackups: number;
  command: string;
  lastRunAt: string | null;
  lastScheduledAt: string | null;
  lastStatus: string | null;
}

export interface CronRunResult {
  success: boolean;
  stdout: string;
  stderr: string;
  exitCode: number | null;
  durationMs: number;
  backupFile: string | null;
}

export interface BackupFile {
  filename: string;
  fullPath: string;
  containerName: string;
  sizeBytes: number;
  modifiedAt: string;
}

export interface FeedbackMessage {
  type: 'ok' | 'err';
  text: string;
}
