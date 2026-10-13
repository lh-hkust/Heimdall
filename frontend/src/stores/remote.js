import { defineStore } from 'pinia'
import { fetchRemote, pullRemote, pushRemote, getCredentials } from '../api'

export const useRemoteStore = defineStore('remote', {
  state: () => ({
    credentials: null,
    operating: false,
  }),
  actions: {
    async fetchRemote(id, remote = 'origin') {
      this.operating = true
      try {
        return await fetchRemote(id, remote)
      } finally {
        this.operating = false
      }
    },
    async pull(id, remote = 'origin', branch = 'HEAD', strategy = undefined) {
      this.operating = true
      try {
        return await pullRemote(id, remote, branch, strategy)
      } finally {
        this.operating = false
      }
    },
    async push(id, remote = 'origin', branch = '', force = false, force_with_lease = false) {
      this.operating = true
      try {
        return await pushRemote(id, remote, branch, force, force_with_lease)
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
