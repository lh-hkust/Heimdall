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
    if (error.config && error.config.method === 'get' && !error.config._retried) {
      // GET requests retry once after 500ms.
      error.config._retried = true
      return new Promise((resolve) => setTimeout(resolve, 500)).then(() => client.request(error.config))
    }
    const status = error.response?.status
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

export default client
