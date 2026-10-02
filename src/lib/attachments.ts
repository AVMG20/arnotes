// Task attachment helpers: upload with progress (XHR — fetch has no upload progress), URLs,
// formatting and file-type classification. Backend contract: docs/openapi.yml → Attachments.
import { ref, type Component } from 'vue'
import { File as FileIcon, FileArchive, FileCode, FileImage, FileMusic, FileSpreadsheet, FileText, FileVideoCamera } from '@lucide/vue'
import { ApiError } from '@/lib/api'
import type { Attachment } from '@/lib/types'

/** Fallback until the server reports its limit (`X-Max-Upload-Bytes` on the list endpoint). */
export const DEFAULT_MAX_UPLOAD_BYTES = 25 * 1024 * 1024

export const attachmentUrl = (a: Pick<Attachment, 'id'>, download = false) => `/api/attachments/${a.id}${download ? '?download=1' : ''}`

/** Only these are rendered inline (mirrors the server's safe-inline list). */
export const isPreviewable = (a: Pick<Attachment, 'mime'>) => ['image/png', 'image/jpeg', 'image/gif', 'image/webp'].includes(a.mime)

export function extensionOf(name: string) {
  const i = name.lastIndexOf('.')
  return i > 0 ? name.slice(i + 1).toLowerCase().slice(0, 5) : ''
}

export function fileIcon(a: Pick<Attachment, 'mime' | 'filename'>): Component {
  const ext = extensionOf(a.filename)
  if (a.mime.startsWith('image/')) return FileImage
  if (a.mime.startsWith('video/')) return FileVideoCamera
  if (a.mime.startsWith('audio/')) return FileMusic
  if (/^(zip|gz|tgz|7z|rar|tar)$/.test(ext)) return FileArchive
  if (/^(xls|xlsx|csv|ods|numbe)$/.test(ext)) return FileSpreadsheet
  if (/^(json|xml|html|htm|js|ts|css|py|rs|go|java|sh|sql|yml|yaml|toml)$/.test(ext)) return FileCode
  if (/^(pdf|doc|docx|odt|rtf|txt|md|log|ppt|pptx|odp)$/.test(ext)) return FileText
  return FileIcon
}

export function formatBytes(n: number) {
  if (n < 1024) return `${n} B`
  if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`
  if (n < 1024 * 1024 * 1024) return `${(n / 1024 / 1024).toFixed(n < 10 * 1024 * 1024 ? 1 : 0)} MB`
  return `${(n / 1024 / 1024 / 1024).toFixed(1)} GB`
}

export class UploadAborted extends Error { constructor() { super('Upload cancelled') } }

/** Uploads one file; `onProgress` gets 0..1. The promise rejects with `UploadAborted` on abort. */
export function uploadAttachment(taskId: number, file: File, onProgress: (fraction: number) => void) {
  const xhr = new XMLHttpRequest()
  const promise = new Promise<Attachment[]>((resolve, reject) => {
    xhr.open('POST', `/api/tasks/${taskId}/attachments`)
    xhr.withCredentials = true
    xhr.upload.onprogress = e => { if (e.lengthComputable) onProgress(e.loaded / e.total) }
    xhr.onload = () => {
      let body: unknown = null
      try { body = JSON.parse(xhr.responseText) } catch { /* non-JSON error page */ }
      if (xhr.status >= 200 && xhr.status < 300 && Array.isArray(body)) resolve(body as Attachment[])
      else {
        const message = (body as { error?: string } | null)?.error
          ?? (xhr.status === 413 ? 'File is too large' : `Upload failed (${xhr.status})`)
        reject(new ApiError(message, xhr.status))
      }
    }
    xhr.onerror = () => reject(new Error('Network error while uploading'))
    xhr.onabort = () => reject(new UploadAborted())
    const form = new FormData()
    form.append('file', file, file.name)
    xhr.send(form)
  })
  return { promise, abort: () => xhr.abort() }
}

/** Clipboard images arrive as "image.png"; give them a unique, readable name. */
export function namePastedFile(file: File) {
  if (file.name && file.name !== 'image.png' && file.name !== 'image.jpg') return file
  const stamp = new Date().toISOString().slice(0, 19).replace(/[-:]/g, '').replace('T', '-')
  const ext = file.type.split('/')[1]?.replace('jpeg', 'jpg') || 'png'
  return new File([file], `pasted-${stamp}.${ext}`, { type: file.type })
}

/** Bumped after an upload made outside the attachments section (e.g. an image pasted into a description). */
export const attachmentsChanged = ref(0)

/**
 * Uploader for rich text editors on a task (description, comments): the file becomes a task
 * attachment and the editor references it inline (image or file chip) by its `/api/attachments/{id}` URL.
 */
export function taskUploader(taskId: number) {
  return async (file: File) => {
    const [created] = await uploadAttachment(taskId, file, () => {}).promise
    attachmentsChanged.value++
    return created ? { url: attachmentUrl(created), name: created.filename, mime: created.mime, size: created.size } : null
  }
}
