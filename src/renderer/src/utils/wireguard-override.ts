import validator from 'validator'
import { stringify } from 'yaml'

export interface WireGuardPeerFields {
  endpoint: string
  publicKey: string
  preSharedKey: string
  allowedIPs: string
  persistentKeepalive: string
}

type WireGuardPeer = WireGuardPeerFields & { reserved?: number[] }

export interface WireGuardInterfaceFields {
  privateKey: string
  address: string
  dns: string
  mtu: string
}

export interface WireGuardFields extends WireGuardInterfaceFields {
  peers: WireGuardPeer[]
  udp?: boolean
}

const interfaceFields = new Set([
  'address',
  'privatekey',
  'dns',
  'mtu',
  'listenport',
  'fwmark',
  'table',
  'preup',
  'postup',
  'predown',
  'postdown',
  'saveconfig'
])
const peerFields = new Set([
  'publickey',
  'presharedkey',
  'endpoint',
  'allowedips',
  'persistentkeepalive'
])
const listFields = new Set(['address', 'dns', 'allowedips'])
type Fields = Map<string, string>

function loonHeader(config: string): RegExpExecArray | null {
  const line = config.trimStart().replace(/^(?:(?:&#x20;|&#32;|&nbsp;)\s*)+/i, '')
  return /^([^=\r\n]+)=\s*wireguard\s*,/i.exec(line)
}

export function getLoonWireGuardName(config: string): string | undefined {
  return loonHeader(config)?.[1].trim() || undefined
}

function splitLoonFields(text: string): string[] {
  const fields: string[] = []
  const brackets: string[] = []
  let quote = ''
  let start = 0
  for (let index = 0; index < text.length; index++) {
    const character = text[index]
    if (quote) {
      if (character === quote) quote = ''
    } else if (character === '"' || character === "'") {
      quote = character
    } else if (character === '[' || character === '{') {
      brackets.push(character === '[' ? ']' : '}')
    } else if (character === ']' || character === '}') {
      if (brackets.pop() !== character) throw new Error('peers')
    } else if (character === ',' && !brackets.length) {
      fields.push(text.slice(start, index).trim())
      start = index + 1
    }
  }
  if (quote || brackets.length) throw new Error('Loon WireGuard')
  fields.push(text.slice(start).trim())
  return fields.filter(Boolean)
}

function readLoonFields(text: string): Fields {
  return new Map(
    splitLoonFields(text).map((field) => {
      const entry = /^([a-z][a-z0-9-]*)\s*=\s*(.+)$/is.exec(field)
      if (!entry) throw new Error('Loon WireGuard')
      const [, key, rawValue] = entry
      const value = /^(['"])(.*)\1$/s.exec(rawValue)?.[2] ?? rawValue
      return [key.toLowerCase(), value]
    })
  )
}

function parseLoonConfig(text: string): WireGuardFields {
  const local = readLoonFields(text)
  const peers = /^\[(.*)\]$/s.exec(local.get('peers') ?? '')
  if (!peers) throw new Error('peers')
  const keepalive = local.get('keepalive') ?? '45'
  const udp = local.get('udp')?.toLowerCase()
  if (udp !== undefined && udp !== 'true' && udp !== 'false') throw new Error('udp')

  return {
    privateKey: local.get('private-key') ?? '',
    address: [local.get('interface-ip'), local.get('interface-ipv6')].filter(Boolean).join(','),
    dns: [local.get('dns'), local.get('dnsv6')].filter(Boolean).join(','),
    mtu: local.get('mtu') ?? '1280',
    udp: udp !== 'false',
    peers: splitLoonFields(peers[1]).map((entry) => {
      const body = /^\{(.*)\}$/s.exec(entry)
      if (!body) throw new Error('peers')
      const peer = readLoonFields(body[1])
      const reserved = peer.get('reserved')
      return {
        endpoint: peer.get('endpoint') ?? '',
        publicKey: peer.get('public-key') ?? '',
        preSharedKey: peer.get('preshared-key') ?? '',
        allowedIPs: peer.get('allowed-ips') ?? '',
        persistentKeepalive: keepalive,
        ...(reserved !== undefined && { reserved: readReserved(reserved) })
      }
    })
  }
}

function readReserved(value: string): number[] {
  const bytes = /^\[(.*)\]$/s.exec(value)?.[1].split(',')
  if (bytes?.length !== 3) throw new Error('reserved')
  return bytes.map((byte) => readInteger(byte.trim(), 'reserved', 0, 255))
}

function parseConfig(config: string): WireGuardFields {
  const header = loonHeader(config)
  if (header) return parseLoonConfig(header.input.slice(header[0].length))

  const local = new Map<string, string>()
  const peers: Fields[] = []
  let fields: Fields | undefined
  for (const rawLine of config.split(/\r?\n/)) {
    const line = rawLine.split('#', 1)[0].trim()
    if (!line) continue
    const section = line.toLowerCase()
    if (section === '[interface]' && !fields) {
      fields = local
    } else if (section === '[peer]' && fields) {
      fields = new Map()
      peers.push(fields)
    } else {
      const entry = /^([a-z][a-z0-9]*)\s*=\s*(.+)$/i.exec(line)
      if (!entry || !fields) throw new Error('[Interface] / [Peer]')
      const key = entry[1].toLowerCase()
      if (!(fields === local ? interfaceFields : peerFields).has(key)) {
        throw new Error('[Interface] / [Peer]')
      }
      const previous = fields.get(key)
      fields.set(key, previous && listFields.has(key) ? previous + ',' + entry[2] : entry[2])
    }
  }
  return {
    privateKey: local.get('privatekey') ?? '',
    address: local.get('address') ?? '',
    dns: local.get('dns') ?? '',
    mtu: local.get('mtu') ?? '',
    peers: peers.map((peer) => ({
      endpoint: peer.get('endpoint') ?? '',
      publicKey: peer.get('publickey') ?? '',
      preSharedKey: peer.get('presharedkey') ?? '',
      allowedIPs: peer.get('allowedips') ?? '',
      persistentKeepalive: peer.get('persistentkeepalive') ?? ''
    }))
  }
}

function readKey(value: string, field: string): string {
  const key = value.trim()
  if (!/^[A-Za-z0-9+/]{43}=$/.test(key)) throw new Error(field)
  return key
}

function readInteger(value: string, field: string, min: number, max: number): number {
  const number = Number(value)
  if (!/^\d+$/.test(value) || number < min || number > max) throw new Error(field)
  return number
}

function readPeer(fields: WireGuardPeer): {
  server: string
  port: number
  'public-key': string
  'pre-shared-key'?: string
  'allowed-ips': string[]
  reserved?: number[]
} {
  const endpoint = /^(?:\[([^\]]+)\]|([^:\s]+)):(\d+)$/.exec(fields.endpoint.trim())
  if (!endpoint) throw new Error('Endpoint')
  const [, ipv6, host, port] = endpoint
  if (
    ipv6
      ? !validator.isIP(ipv6, 6)
      : !validator.isIP(host, 4) &&
        !validator.isFQDN(host, { require_tld: false, allow_trailing_dot: true })
  ) {
    throw new Error('Endpoint')
  }
  const allowedIPs = fields.allowedIPs.split(',').map((value) => {
    const route = value.trim()
    if (validator.isIPRange(route)) return route
    if (validator.isIP(route, 4)) return route + '/32'
    if (validator.isIP(route, 6)) return route + '/128'
    throw new Error('AllowedIPs')
  })
  const preSharedKey = fields.preSharedKey.trim()
  return {
    server: ipv6 ?? host,
    port: readInteger(port, 'Endpoint', 1, 65535),
    'public-key': readKey(fields.publicKey, 'PublicKey'),
    ...(preSharedKey && { 'pre-shared-key': readKey(preSharedKey, 'PresharedKey') }),
    'allowed-ips': allowedIPs,
    ...(fields.reserved && { reserved: fields.reserved })
  }
}

export function createWireGuardOverride(name: string, config: string | WireGuardFields): string {
  const fields = typeof config === 'string' ? parseConfig(config) : config
  const { peers } = fields
  if (!peers.length) throw new Error('[Peer]')
  const privateKey = readKey(fields.privateKey, 'PrivateKey')
  const addresses = new Map<string, string>()
  for (const value of fields.address.split(',')) {
    const address = value.trim()
    if (!validator.isIP(address) && !validator.isIPRange(address)) throw new Error('Address')
    const key = validator.isIP(address.split('/')[0], 4) ? 'ip' : 'ipv6'
    if (addresses.has(key) && addresses.get(key) !== address) throw new Error('Address')
    addresses.set(key, address)
  }
  const mtu = fields.mtu.trim()
  // Mihomo applies one keepalive interval to all peers.
  const keepalives = peers.map((peer) => {
    const value = peer.persistentKeepalive.trim() || '0'
    return value.toLowerCase() === 'off' ? 0 : readInteger(value, 'PersistentKeepalive', 0, 65535)
  })
  if (!keepalives.every((value) => value === keepalives[0])) {
    throw new Error('PersistentKeepalive')
  }
  const dns = fields.dns
    .split(',')
    .map((value) => value.trim())
    .filter((value) => validator.isIP(value))

  return stringify({
    'proxies+': [
      {
        name,
        type: 'wireguard',
        ...Object.fromEntries(addresses),
        'private-key': privateKey,
        peers: peers.map(readPeer),
        udp: fields.udp ?? true,
        ...(mtu && { mtu: readInteger(mtu, 'MTU', 0, 65535) }),
        ...(keepalives[0] && { 'persistent-keepalive': keepalives[0] }),
        ...(dns.length && { 'remote-dns-resolve': true, dns })
      }
    ]
  })
}
