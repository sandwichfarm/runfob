// Fixed, fictional job summaries for the design review. No logs or credentials.
const jobs = [
  ['Build Linux x64','Release','main',['Check out','Restore cache','Compile','Package','Upload artifact']],
  ['Integration tests','Checks','feat/cache',['Check out','Install dependencies','Start fixtures','Run tests','Collect reports']],
  ['Lint and format','Checks','fix/paths',['Check out','Install dependencies','Lint','Check formatting','Report']],
  ['Publish docs','Pages','main',['Check out','Install dependencies','Build site','Check links','Upload pages']],
  ['Build CLI','Release','main',['Check out','Restore cache','Compile','Strip symbols','Upload CLI']],
  ['Unit tests','Checks','feat/cache',['Check out','Install dependencies','Prepare fixtures','Run tests','Collect coverage']]
]
// Job, worker slot, outcome, duration, mean CPU, peak GiB, inbound MiB, outbound MiB
const rows = [
 [0,1,'passed',372,161,2.8,154,38], [1,2,'failed',243,129,1.9,87,6],
 [2,3,'passed',54,78,.7,24,1], [3,3,'passed',126,91,1.1,62,18],
 [1,2,'passed',201,114,1.7,66,8], [0,1,'passed',409,163,3.1,217,40],
 [4,2,'passed',188,158,2.1,103,22], [5,3,'passed',96,110,1.3,46,3],
 [2,1,'passed',63,65,.8,31,1], [1,2,'canceled',81,83,1.2,68,1],
 [4,1,'passed',153,149,2.2,107,21], [0,3,'passed',348,171,2.9,191,41],
 [3,2,'passed',113,104,1,55,17], [5,1,'passed',119,122,1.5,49,5],
 [2,3,'passed',46,74,.7,28,2], [1,1,'passed',212,133,2,70,6],
 [0,2,'failed',293,176,3.4,228,2], [5,3,'passed',83,132,1.1,53,4],
 [4,2,'passed',197,157,2.5,121,26], [3,1,'passed',132,85,1.2,67,16],
 [0,3,'passed',387,159,2.7,196,36], [2,2,'passed',61,81,.8,32,1],
 [1,1,'passed',258,137,2.3,82,6], [5,3,'passed',105,128,1.2,59,3]
]
export const formatTime = s => [Math.floor(s/60),Math.floor(s%60)].map(n=>String(n).padStart(2,'0')).join(':')
const clock = s => new Date(s*1000).toISOString().slice(11,19)
function makeSteps(names,seconds,result,jobIndex){
  const shares=jobIndex===0||jobIndex===4?[.03,.12,.68,.07,.10]:[.04,.18,.12,.58,.08]
  const end=result==='failed'?(jobIndex===0?2:3):result==='canceled'?2:4
  let left=seconds
  return names.slice(0,end+1).map((name,i)=>{
    const duration=i===end?left:Math.max(1,Math.floor(shares[i]*seconds))
    left-=duration
    return {name,seconds:duration,result:i===end?result:'passed'}
  })
}
export const RUNS=rows.map(([index,slot,result,seconds,cpu,peak,download,upload],i)=>{
  const [job,workflow,ref,names]=jobs[index]
  const id=1847-i
  const stop=18*3600+21*60+17-i*318
  const commit=((id*49273+12346789)%0xfffffff).toString(16).padStart(7,'0')
  return {id,job,workflow,ref,commit,slot:'0'+slot,result,seconds,cpu,peak,download,upload,
    start:clock(stop-seconds),stop:clock(stop),steps:makeSteps(names,seconds,result,index)}
})
export function summary(runs){
  const times=runs.map(r=>r.seconds).sort((a,b)=>a-b)
  const total=runs.length
  const n=Math.floor(total/2)
  const count=result=>runs.filter(r=>r.result===result).length
  const passed=count('passed')
  return {passed,failed:count('failed'),canceled:count('canceled'),total,
    median:total?Math.round((times[n]+times[(total-1)>>1])/2):0,
    rate:total?Math.round(100*passed/total):0, seconds:times.reduce((a,b)=>a+b,0)}
}

// An attached drive may contain an encrypted set of saved summaries from an earlier boot.
export const EARLIER = RUNS.slice(4,16).map((r,i)=>{
  const seconds=Math.round(r.seconds*(.85+.08*(i%5)))
  const result=i===6?'failed':'passed'
  const stop=21*3600+40*60-i*460
  const jobIndex=jobs.findIndex(([title])=>title===r.job)
  return {...r,earlier:true,id:1823-i,result,start:clock(stop-seconds),stop:clock(stop),seconds,
    commit:(0xa8e16b-i*3271).toString(16),cpu:r.cpu-7,download:r.download+3,upload:r.upload+2,
    steps:makeSteps(jobs[jobIndex][3],seconds,result,jobIndex)}
})

export function finishRun(worker,id,elapsed){
  const jobIndex=jobs.findIndex(([title])=>title===worker.job)
  const stop=18*3600+29*60+elapsed
  const seconds=worker.age+elapsed
  return {...RUNS[jobIndex],id,job:worker.job,slot:worker.id,result:'passed',seconds,commit:worker.commit,
    start:clock(stop-seconds), stop:clock(stop),steps:makeSteps(jobs[jobIndex][3],seconds,'passed',jobIndex)}
}
