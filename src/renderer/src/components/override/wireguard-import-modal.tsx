import {
  Button,
  Input,
  Modal,
  ModalBody,
  ModalContent,
  ModalFooter,
  ModalHeader,
  Tab,
  Tabs,
  Textarea
} from '@heroui/react'
import { addOverrideItem } from '@renderer/utils/ipc'
import { useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import {
  createWireGuardOverride,
  getLoonWireGuardName
} from '../../../../shared/wireguard-override'
import WireGuardFieldsForm, { createWireGuardDraft } from './wireguard-fields'

type Mode = 'fields' | 'paste'

interface Props {
  onClose: () => void
  onImported: () => void
}

async function decodeQrImage(file: Blob): Promise<string | undefined> {
  const { default: jsQR } = await import('jsqr')
  const bitmap = await createImageBitmap(file)
  try {
    const scale = Math.min(1, 2048 / Math.max(bitmap.width, bitmap.height))
    const canvas = document.createElement('canvas')
    canvas.width = Math.max(1, Math.round(bitmap.width * scale))
    canvas.height = Math.max(1, Math.round(bitmap.height * scale))
    const context = canvas.getContext('2d', { alpha: false })
    if (!context) return
    context.fillStyle = '#fff'
    context.fillRect(0, 0, canvas.width, canvas.height)
    context.drawImage(bitmap, 0, 0, canvas.width, canvas.height)
    const image = context.getImageData(0, 0, canvas.width, canvas.height)
    return jsQR(image.data, image.width, image.height)?.data
  } finally {
    bitmap.close()
  }
}

async function readClipboardImage(): Promise<Blob | undefined> {
  for (const item of await navigator.clipboard.read()) {
    const type = item.types.find((type) => type.startsWith('image/'))
    if (type) return item.getType(type)
  }
  return undefined
}

function WireGuardImportModal({ onClose, onImported }: Props): React.JSX.Element {
  const { t } = useTranslation()
  const [customName, setCustomName] = useState<string>()
  const [mode, setMode] = useState<Mode>('fields')
  const [fields, setFields] = useState(createWireGuardDraft)
  const [config, setConfig] = useState('')
  const name =
    customName ?? (mode === 'paste' ? getLoonWireGuardName(config) : undefined) ?? 'WireGuard'
  const [error, setError] = useState('')
  const [busy, setBusy] = useState<'image' | 'save'>()
  const operation = useRef(false)
  const input = useRef<HTMLInputElement>(null)

  const importImage = async (getImage: () => Promise<Blob | undefined>): Promise<void> => {
    if (operation.current) return
    operation.current = true
    setBusy('image')
    setError('')
    try {
      const image = await getImage()
      const content = image && (await decodeQrImage(image))
      if (content) {
        setConfig(content)
        setMode('paste')
      } else {
        setError(t('override.wireguard.qrError'))
      }
    } catch {
      setError(t('override.wireguard.qrError'))
    } finally {
      operation.current = false
      setBusy(undefined)
    }
  }

  const save = async (): Promise<void> => {
    if (operation.current || !name.trim() || (mode === 'paste' && !config.trim())) return
    let file: string
    try {
      file = createWireGuardOverride(name.trim(), mode === 'paste' ? config : fields)
    } catch (e) {
      const field = e instanceof Error ? e.message : ''
      setError(t('override.wireguard.configError', { field }))
      return
    }

    operation.current = true
    setBusy('save')
    setError('')
    try {
      await addOverrideItem({ name: name.trim(), type: 'local', ext: 'yaml', file })
      onImported()
    } catch {
      setError(t('override.wireguard.saveError'))
    } finally {
      operation.current = false
      setBusy(undefined)
    }
  }

  return (
    <Modal
      isOpen
      hideCloseButton
      isDismissable={!busy}
      isKeyboardDismissDisabled={Boolean(busy)}
      onClose={onClose}
      backdrop="blur"
      classNames={{ backdrop: 'top-[48px]' }}
      scrollBehavior="inside"
      size="lg"
    >
      <ModalContent
        onPaste={(event) => {
          const image = Array.from(event.clipboardData.files).find((file) =>
            file.type.startsWith('image/')
          )
          if (!image) return
          event.preventDefault()
          void importImage(async () => image)
        }}
      >
        <ModalHeader className="flex app-drag">{t('override.actions.addWireGuard')}</ModalHeader>
        <ModalBody>
          <Input
            label={t('override.editInfo.name')}
            value={name}
            onValueChange={setCustomName}
            isDisabled={Boolean(busy)}
          />
          <Tabs
            aria-label={t('override.actions.addWireGuard')}
            size="sm"
            radius="full"
            color="primary"
            fullWidth
            isDisabled={Boolean(busy)}
            selectedKey={mode}
            onSelectionChange={(key) => {
              setMode(key === 'paste' ? 'paste' : 'fields')
              setError('')
            }}
            classNames={{ panel: 'p-0' }}
          >
            <Tab key="fields" title={t('override.wireguard.modeFields')}>
              <WireGuardFieldsForm
                value={fields}
                disabled={Boolean(busy)}
                onChange={(value) => {
                  setFields(value)
                  setError('')
                }}
              />
            </Tab>
            <Tab key="paste" title={t('override.wireguard.modePaste')}>
              <div className="flex flex-col gap-3">
                <div className="flex flex-wrap gap-2">
                  <input
                    ref={input}
                    type="file"
                    accept="image/*"
                    hidden
                    onChange={(event) => {
                      const image = event.currentTarget.files?.[0]
                      event.currentTarget.value = ''
                      if (image) void importImage(async () => image)
                    }}
                  />
                  <Button
                    size="sm"
                    variant="flat"
                    isDisabled={Boolean(busy)}
                    onPress={() => input.current?.click()}
                  >
                    {t('override.wireguard.uploadQr')}
                  </Button>
                  <Button
                    size="sm"
                    variant="flat"
                    isDisabled={Boolean(busy)}
                    onPress={() => void importImage(readClipboardImage)}
                  >
                    {t('override.wireguard.pasteQr')}
                  </Button>
                </div>
                <Textarea
                  label={t('override.wireguard.config')}
                  description={t('override.wireguard.configFormats')}
                  placeholder={'[Interface]\n…\n[Peer]\n…'}
                  value={config}
                  minRows={6}
                  maxRows={12}
                  spellCheck="false"
                  isDisabled={Boolean(busy)}
                  onValueChange={(value) => {
                    setConfig(value)
                    setError('')
                  }}
                />
              </div>
            </Tab>
          </Tabs>
          {error && (
            <p role="alert" className="text-sm text-danger">
              {error}
            </p>
          )}
        </ModalBody>
        <ModalFooter>
          <Button size="sm" variant="light" isDisabled={Boolean(busy)} onPress={onClose}>
            {t('common.cancel')}
          </Button>
          <Button
            size="sm"
            color="primary"
            isDisabled={busy === 'image' || !name.trim() || (mode === 'paste' && !config.trim())}
            isLoading={busy === 'save'}
            onPress={save}
          >
            {t('override.import')}
          </Button>
        </ModalFooter>
      </ModalContent>
    </Modal>
  )
}

export default WireGuardImportModal
