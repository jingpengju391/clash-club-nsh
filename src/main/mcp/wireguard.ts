import { randomUUID } from 'node:crypto'
import * as z from 'zod/v4'
import { createWireGuardOverride, getLoonWireGuardName } from '../../shared/wireguard-override'
import { addOverrideItem, removeOverrideItem } from '../config'
import { updateProfileConfig } from '../config/profile'
import { displayNameSchema } from './editing'
import { McpToolError } from './errors'

const keySchema = z
  .string()
  .trim()
  .regex(/^[A-Za-z0-9+/]{43}=$/)
const ipListSchema = z.array(z.string().trim().min(1).max(64)).min(1).max(128)

export const wireGuardFieldsSchema = z.strictObject({
  privateKey: keySchema,
  addresses: ipListSchema.max(2),
  dns: ipListSchema.optional(),
  mtu: z.number().int().min(0).max(65535).optional(),
  udp: z.boolean().optional(),
  peers: z
    .array(
      z.strictObject({
        endpoint: z.string().trim().min(1).max(260),
        publicKey: keySchema,
        preSharedKey: keySchema.optional(),
        allowedIPs: ipListSchema,
        persistentKeepalive: z.number().int().min(0).max(65535).optional(),
        reserved: z.array(z.number().int().min(0).max(255)).length(3).optional()
      })
    )
    .min(1)
    .max(32)
})

interface ImportOptions {
  name?: string
  config?: string
  fields?: z.output<typeof wireGuardFieldsSchema>
  profileId?: string
  global?: boolean
}

export function wireGuardOverrideName({ name, config }: ImportOptions): string {
  const candidate = name ?? (config ? getLoonWireGuardName(config) : undefined) ?? 'WireGuard'
  const parsed = displayNameSchema.safeParse(candidate)
  if (!parsed.success) {
    throw new McpToolError('Provide a valid WireGuard override name.', 'INVALID_ARGUMENT')
  }
  return parsed.data
}

export async function importWireGuardOverride(options: ImportOptions): Promise<{
  id: string
  name: string
  global: boolean
  profileId?: string
}> {
  const { config, fields, profileId, global = false } = options
  const name = wireGuardOverrideName(options)
  let file: string
  try {
    file = createWireGuardOverride(
      name,
      fields
        ? {
            privateKey: fields.privateKey,
            address: fields.addresses.join(','),
            dns: fields.dns?.join(',') ?? '',
            mtu: fields.mtu?.toString() ?? '',
            udp: fields.udp,
            peers: fields.peers.map((peer) => ({
              ...peer,
              preSharedKey: peer.preSharedKey ?? '',
              allowedIPs: peer.allowedIPs.join(','),
              persistentKeepalive: peer.persistentKeepalive?.toString() ?? ''
            }))
          }
        : (config ?? '')
    )
  } catch {
    throw new McpToolError(
      'Invalid WireGuard configuration. Check interface addresses, keys, peers and endpoints.',
      'VALIDATION_FAILED'
    )
  }

  const id = randomUUID()
  await addOverrideItem({ id, name, type: 'local', ext: 'yaml', file, global })
  if (profileId !== undefined) {
    try {
      await updateProfileConfig((config) => {
        const profile = config.items.find((item) => item.id === profileId)
        if (!profile) throw new McpToolError('Profile does not exist.', 'NOT_FOUND')
        profile.override = [...(profile.override ?? []), id]
        return config
      })
    } catch (error) {
      try {
        await removeOverrideItem(id)
      } catch {
        throw new McpToolError(
          'The profile could not be updated and the new override could not be removed. Check the override list.',
          'ROLLBACK_FAILED'
        )
      }
      throw error
    }
  }
  return { id, name, global, ...(profileId !== undefined && { profileId }) }
}
