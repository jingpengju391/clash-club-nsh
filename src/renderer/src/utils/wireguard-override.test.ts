import { describe, expect, it } from 'vitest'
import { parse } from 'yaml'
import { deepMerge } from '../../../main/utils/merge'
import { createWireGuardOverride, getLoonWireGuardName } from './wireguard-override'

const privateKey = 'A'.repeat(43) + '='
const publicKey = 'B'.repeat(42) + 'A='
const preSharedKey = 'C'.repeat(42) + 'A='

const config = `
[Interface]
PrivateKey = ${privateKey}
Address = 10.0.0.2/24
Address = fd00::2/64
DNS = 1.1.1.1, example.test
MTU = 1420
PostUp = example-command

[Peer]
PublicKey = ${publicKey}
PresharedKey = ${preSharedKey}
Endpoint = [2001:db8::1]:51820 # IPv6 endpoint
AllowedIPs = 10.0.0.0/24
AllowedIPs = fd00::/64
PersistentKeepalive = 25
`

describe('createWireGuardOverride', () => {
  it('appends a dual-stack WireGuard proxy to the existing subscription', () => {
    const name = 'WG # test'
    const override = createWireGuardOverride(name, config.replaceAll('\n', '\r\n'))
    const existing = { name: 'existing', type: 'direct' }
    const profile = deepMerge({ proxies: [existing] }, parse(override), true)

    expect(profile.proxies).toEqual([
      existing,
      {
        name,
        type: 'wireguard',
        ip: '10.0.0.2/24',
        ipv6: 'fd00::2/64',
        'private-key': privateKey,
        peers: [
          {
            server: '2001:db8::1',
            port: 51820,
            'public-key': publicKey,
            'pre-shared-key': preSharedKey,
            'allowed-ips': ['10.0.0.0/24', 'fd00::/64']
          }
        ],
        udp: true,
        mtu: 1420,
        'persistent-keepalive': 25,
        'remote-dns-resolve': true,
        dns: ['1.1.1.1']
      }
    ])
    expect(override).not.toContain('example-command')
  })

  it('uses the same conversion for manually entered fields and pasted configuration', () => {
    const manual = createWireGuardOverride('WG', {
      privateKey: ` ${privateKey} `,
      address: '10.0.0.2/24, fd00::2/64',
      dns: '1.1.1.1',
      mtu: '1420',
      peers: [
        {
          endpoint: '[2001:db8::1]:51820',
          publicKey,
          preSharedKey,
          allowedIPs: '10.0.0.0/24, fd00::/64',
          persistentKeepalive: '25'
        }
      ]
    })
    expect(manual).toEqual(createWireGuardOverride('WG', config))
  })

  it('preserves separate peer routes and supports hostname endpoints', () => {
    const override = createWireGuardOverride(
      'WG',
      config +
        `
[Peer]
PublicKey = ${'D'.repeat(42)}A=
Endpoint = vpn.example.test:51821
AllowedIPs = 192.168.1.1
PersistentKeepalive = 25
`
    )
    expect(parse(override)['proxies+'][0].peers).toMatchObject([
      { server: '2001:db8::1', 'allowed-ips': ['10.0.0.0/24', 'fd00::/64'] },
      { server: 'vpn.example.test', port: 51821, 'allowed-ips': ['192.168.1.1/32'] }
    ])
  })

  it('imports a Loon node name, quoted keys, and comma-separated allowed IPs', () => {
    const loon = `&#x20;SZ = WireGuard,interface-ip=10.0.8.2,private-key="${privateKey}",mtu=1420,dns=119.29.29.29,keepalive=25,peers=[{public-key="${publicKey}",allowed-ips="192.168.0.0/16,10.0.8.0/24",endpoint=192.0.2.1:51820,preshared-key="${preSharedKey}"}]`
    const name = getLoonWireGuardName(loon)
    expect(name).toBe('SZ')
    expect(parse(createWireGuardOverride(name ?? '', loon))['proxies+'][0]).toEqual({
      name: 'SZ',
      type: 'wireguard',
      ip: '10.0.8.2',
      'private-key': privateKey,
      mtu: 1420,
      udp: true,
      'persistent-keepalive': 25,
      'remote-dns-resolve': true,
      dns: ['119.29.29.29'],
      peers: [
        {
          server: '192.0.2.1',
          port: 51820,
          'public-key': publicKey,
          'pre-shared-key': preSharedKey,
          'allowed-ips': ['192.168.0.0/16', '10.0.8.0/24']
        }
      ]
    })
  })

  it('retains Loon IPv6, multiple peers, reserved bytes and defaults', () => {
    const loon = `Loon = WireGuard,interface-ipv6=2001:db8::2,private-key=${privateKey},
dnsv6=2001:db8::4,udp=false,
peers=[{public-key=${publicKey},allowed-ips="::/0",endpoint=[2001:db8::1]:51820,reserved=[1,2,3]},
{public-key=${preSharedKey},allowed-ips="10.0.0.0/8",endpoint=wg.example.test:51821}]`
    const node = parse(createWireGuardOverride('Loon', loon))['proxies+'][0]
    expect(node).toMatchObject({
      ipv6: '2001:db8::2',
      mtu: 1280,
      udp: false,
      'persistent-keepalive': 45,
      dns: ['2001:db8::4'],
      peers: [
        { server: '2001:db8::1', port: 51820, reserved: [1, 2, 3] },
        { server: 'wg.example.test', port: 51821 }
      ]
    })
    expect(() => createWireGuardOverride('Loon', loon.slice(0, -1))).toThrow('Loon WireGuard')
  })

  it.each([
    ['unrelated QR content', 'https://example.test', '[Interface] / [Peer]'],
    ['invalid key', config.replace(privateKey, 'invalid'), 'PrivateKey'],
    ['invalid port', config.replace('51820', '65536'), 'Endpoint'],
    ['invalid route', config.replace('fd00::/64', 'fd00::/129'), 'AllowedIPs']
  ])('rejects %s', (_label, text, error) => {
    expect(() => createWireGuardOverride('WG', text)).toThrow(error)
  })
})
