import { Button, Input } from '@heroui/react'
import { nanoid } from 'nanoid'
import { useTranslation } from 'react-i18next'
import type {
  WireGuardFields,
  WireGuardInterfaceFields,
  WireGuardPeerFields
} from '../../../../shared/wireguard-override'

type PeerDraft = WireGuardPeerFields & { id: string }

export interface WireGuardDraft extends WireGuardFields {
  peers: PeerDraft[]
}

function createPeer(): PeerDraft {
  return {
    id: nanoid(),
    endpoint: '',
    publicKey: '',
    preSharedKey: '',
    allowedIPs: '',
    persistentKeepalive: ''
  }
}

export function createWireGuardDraft(): WireGuardDraft {
  return { privateKey: '', address: '', dns: '', mtu: '', peers: [createPeer()] }
}

type Field<K> = {
  key: K
  required?: boolean
  type?: 'password'
  inputMode?: 'numeric'
  placeholder?: string
}

const interfaceFields: Field<keyof WireGuardInterfaceFields>[] = [
  { key: 'privateKey', required: true, type: 'password' },
  { key: 'address', required: true, placeholder: '10.0.0.2/32, fd00::2/128' },
  { key: 'dns', placeholder: '1.1.1.1, 9.9.9.9' },
  { key: 'mtu', inputMode: 'numeric', placeholder: '1420' }
]
const peerFields: Field<keyof WireGuardPeerFields>[] = [
  { key: 'endpoint', required: true, placeholder: 'vpn.example.com:51820' },
  { key: 'publicKey', required: true },
  { key: 'preSharedKey', type: 'password' },
  { key: 'allowedIPs', required: true, placeholder: '0.0.0.0/0, ::/0' },
  { key: 'persistentKeepalive', inputMode: 'numeric', placeholder: '25' }
]

interface Props {
  value: WireGuardDraft
  onChange: (value: WireGuardDraft) => void
  disabled: boolean
}

export default function WireGuardFieldsForm({
  value,
  onChange,
  disabled
}: Props): React.JSX.Element {
  const { t } = useTranslation()

  const renderField = <K extends keyof WireGuardInterfaceFields | keyof WireGuardPeerFields>(
    field: Field<K>,
    values: Record<K, string>,
    update: (key: K, value: string) => void
  ): React.JSX.Element => (
    <Input
      key={field.key}
      size="sm"
      label={t(`override.wireguard.field.${field.key}`)}
      isRequired={field.required}
      isDisabled={disabled}
      type={field.type}
      inputMode={field.inputMode}
      placeholder={field.placeholder}
      autoComplete="off"
      spellCheck="false"
      value={values[field.key]}
      onValueChange={(next) => update(field.key, next)}
    />
  )

  return (
    <div className="flex flex-col gap-3">
      <fieldset className="flex min-w-0 flex-col gap-2">
        <legend className="mb-2 text-sm font-medium">{t('override.wireguard.interface')}</legend>
        {interfaceFields.map((field) =>
          renderField(field, value, (key, next) => onChange({ ...value, [key]: next }))
        )}
      </fieldset>
      {value.peers.map((peer, index) => (
        <fieldset key={peer.id} className="flex min-w-0 flex-col gap-2">
          <legend className="mb-2 text-sm font-medium">
            {t('override.wireguard.peer', { number: index + 1 })}
          </legend>
          {peerFields.map((field) =>
            renderField(field, peer, (key, next) =>
              onChange({
                ...value,
                peers: value.peers.map((entry) =>
                  entry.id === peer.id ? { ...entry, [key]: next } : entry
                )
              })
            )
          )}
          {value.peers.length > 1 && (
            <Button
              className="self-end"
              size="sm"
              variant="light"
              color="danger"
              aria-label={t('override.wireguard.removePeer', { number: index + 1 })}
              isDisabled={disabled}
              onPress={() =>
                onChange({ ...value, peers: value.peers.filter((entry) => entry.id !== peer.id) })
              }
            >
              {t('common.delete')}
            </Button>
          )}
        </fieldset>
      ))}
      <Button
        size="sm"
        variant="flat"
        className="self-start"
        isDisabled={disabled}
        onPress={() => onChange({ ...value, peers: [...value.peers, createPeer()] })}
      >
        {t('override.wireguard.addPeer')}
      </Button>
    </div>
  )
}
