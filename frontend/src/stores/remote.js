import { defineStore } from 'pinia'
import { fetchRemote, pullRemote, pushRemote, getCredentials } from '../api'

export const useRemoteStore = defineStore('remote', {
  state: () => ({
    credentials: null,
    operating: false,
  }),
  actions: {
    async fetchRemote(id, remote = 'origin', opts = {}) {
      this.operating = true
      try {
        return await fetchRemote(id, remote, opts)
      } finally {
        this.operating = false
      }
    },
    async pull(id, remote = 'origin', branch = 'HEAD', strategy = undefined, opts = {}) {
      this.operating = true
      try {
        return await pullRemote(id, remote, branch, strategy, opts)
      } finally {
        this.operating = false
      }
    },
    async push(id, remote = 'origin', branch = '', force = false, force_with_lease = false, opts = {}) {
      this.operating = true
      try {
        return await pushRemote(id, remote, branch, force, force_with_lease, opts)
      } finally {
        this.operating = false
      }
    },
    async loadCredentials() {
      this.credentials = await getCredentials()
      return this.credentials
    },
  },
})
