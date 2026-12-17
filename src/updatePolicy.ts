export type UpdatePolicy = 'auto' | 'notify' | 'manual'

export interface RepositoryPreferences {
  sources: string[]
  proxy: string
  updatePolicy: UpdatePolicy
}

export function isNewer(candidate: string, installed: string) {
  const version = /^(\d+)\.(\d+)\.(\d+)(?:-([\w.-]+))?(?:\+[\w.-]+)?$/
  const from = installed.match(version)
  const to = candidate.match(version)
  if (!from || !to) return false
  for (let i = 1; i <= 3; i++) {
    const diff = BigInt(to[i]) - BigInt(from[i])
    if (diff) return diff > 0n
  }
  if (!from[4] || !to[4]) return Boolean(from[4] && !to[4])
  const oldParts = from[4].split('.')
  const newParts = to[4].split('.')
  for (let i = 0; i < Math.min(oldParts.length, newParts.length); i++) {
    const previous = oldParts[i]
    const next = newParts[i]
    if (previous === next) continue
    const prevNumber = /^\d+$/.test(previous)
    const nextNumber = /^\d+$/.test(next)
    if (prevNumber && nextNumber) return BigInt(next) > BigInt(previous)
    if (prevNumber !== nextNumber) return prevNumber
    return next > previous
  }
  return newParts.length > oldParts.length
}
