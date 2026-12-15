export const minInterval = 300
export const maxInterval = 3000

export function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
}

export function validInterval(value: unknown): value is number {
  return typeof value === 'number' && Number.isInteger(value) && value >= minInterval && value <= maxInterval
}

export function readDefaults(workspace: unknown) {
  const data = isRecord(workspace) ? workspace : {}
  return {
    sampleIntervalMs: validInterval(data.sampleIntervalMs) ? data.sampleIntervalMs : 700,
    requireHandbook: data.requireHandbook === true,
  }
}
