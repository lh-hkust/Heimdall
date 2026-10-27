const BASE='http://localhost:2652'
const html=await (await fetch(BASE)).text()
const csrf=html.match(/name="heimdall-csrf" content="([^"]+)"/)[1]
const r=await fetch(BASE+'/api/projects',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({path:process.argv[2]})})
const id=(await r.json()).id
const results=await Promise.all(Array.from({length:8},async()=>{
  const x=await fetch(`${BASE}/api/vcslog/${id}/commits?per_page=10`)
  const j=await x.json()
  return {s:x.status, n:j.node_elements?.length}
}))
console.log(JSON.stringify(results))
const inv=await fetch(BASE+'/api/vcslog/cache/invalidate',{method:'POST',headers:{'X-Heimdall-CSRF':csrf}})
console.log('invalidate',inv.status)
process.exit(0)
