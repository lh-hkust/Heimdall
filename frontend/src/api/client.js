import axios from 'axios'
import { ElMessage } from 'element-plus'

// Read startup token injected by the backend into the page meta tag.
function csrfToken() {
  const meta = document.querySelector('meta[name="heimdall-csrf"]')
  return meta ? meta.getAttribute('content') : '1'
}

const client = axios.create({
  baseURL: '/api',
  timeout: 15000,
})

// Request interceptor: add the CSRF header on all requests.
client.interceptors.request.use((config) => {
  config.headers['X-Heimdall-CSRF'] = csrfToken()
  return config
})

// Response interceptor: unified error handling.
client.interceptors.response.use(
  (response) => response.data,
  (error) => {
    const status = error.response?.status
    // 仅对 5xx 服务器错误或网络错误（无 response）重试一次；4xx 不重试。
    const isRetryable = !error.response || (status >= 500 && status < 600)
    if (
      error.config &&
      error.config.method === 'get' &&
      !error.config._retried &&
      isRetryable
    ) {
      error.config._retried = true
      return new Promise((resolve) => setTimeout(resolve, 500)).then(() => client.request(error.config))
    }
    const payload = error.response?.data?.error
    if (!error.response) {
      ElMessage.error('无法连接到服务器')
    } else if (payload) {
      ElMessage.error(payload.message || `请求失败 (${status})`)
    } else {
      ElMessage.error(`请求失败 (${status})`)
    }
    return Promise.reject(error)
  }
)

// Extract the backend error message from an axios error, falling back to a
// caller-provided message when no structured error payload is present.
// Example: ElMessage.error(handleError(e, '暂存失败'))
export function handleError(e, fallback) {
  return e?.response?.data?.error?.message || fallback
}

export default client
