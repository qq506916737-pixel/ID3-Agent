import {useCallback,useEffect,useMemo,useRef,useState,useDeferredValue} from 'react'
import {createRoot} from 'react-dom/client'
import {Channel,invoke} from '@tauri-apps/api/core'
import {getCurrentWebview} from '@tauri-apps/api/webview'
import {FolderOpen,FilePlus2,Search,Trash2,Settings2,ArrowDownToLine,ChevronDown,ScanSearch,Square,AudioLines,ShieldCheck,ChevronLeft,ChevronRight,LoaderCircle,X,ListFilter,TriangleAlert,Disc3,Music2,Sparkles} from 'lucide-react'
import {Inspector,Preferences,Art} from './Detail'
import {duration,config,statuses,GROQ_DEFAULT_BASE,GROQ_DEFAULT_MODEL,type Song,type ResultData,type Phase,type Update} from './types'
import icon from './icon.svg'
import './style.css'

type Scan={songs:Song[];skipped:number}
const pageSize=80
const filters:Record<string,string>={all:'全部歌曲',idle:'未查询',matched:'已匹配',partial:'部分匹配',unresolved:'未确定',failed:'失败',issue:'原标签异常'}
const isDesktop='__TAURI_INTERNALS__' in window
function App(){
 const [songs,setSongs]=useState<Song[]>([])
 const [selected,setSelected]=useState<Set<string>>(new Set())
 const [focus,setFocus]=useState('')
 const [results,setResults]=useState<Record<string,ResultData>>({})
 const [phases,setPhases]=useState<Record<string,'queued'|'running'>>({})
 const [work,setWork]=useState('')
 const [total,setTotal]=useState(0)
 const [q,setQ]=useState('')
 const search=useDeferredValue(q.trim().toLowerCase())
 const [filter,setFilter]=useState('all')
 const [page,setPage]=useState(0)
 const [drag,setDrag]=useState(false)
 const [nested,setNested]=useState(true)
 const [settings,setSettings]=useState(config)
 const [llmEnv,setLlmEnv]=useState<boolean[]>([false,false,false])
 const [caps,setCaps]=useState<boolean[]>([])
 const [spotifyEnv,setSpotifyEnv]=useState(false)
 const [defaultOutDir,setDefaultOutDir]=useState('')
 useEffect(()=>{if(isDesktop)void invoke<boolean[]>('audio_capabilities').then(setCaps).catch(()=>setCaps([]))},[])
 useEffect(()=>{if(isDesktop)void invoke<boolean>('spotify_env_capabilities').then(setSpotifyEnv).catch(()=>setSpotifyEnv(false))},[])
 useEffect(()=>{if(isDesktop)void invoke<string>('default_output_dir').then(setDefaultOutDir).catch(()=>setDefaultOutDir(''))},[])
 useEffect(()=>{
    if(isDesktop)void invoke<boolean[]>('llm_env_capabilities').then(env=>{
        setLlmEnv(env)
        const hasGroqKey=!!env[0]
        const savedBase=localStorage.getItem('modelBase')
        const savedGroq=localStorage.getItem('groq')
        if(hasGroqKey&&savedBase===null&&(savedGroq===null||savedGroq==='true')){
          setSettings(prev=>prev.llm_base?prev:{
            ...prev,
            llm_base:GROQ_DEFAULT_BASE,
            model:prev.model||GROQ_DEFAULT_MODEL,
            llm_web_search:true,
            groq:false,
          })
        }
    }).catch(()=>setLlmEnv([false,false,false]))
 },[])
 const [prefs,setPrefs]=useState(false)
 const [menu,setMenu]=useState(false)
 const [tip,setTip]=useState('')
 const timer=useRef<number|undefined>(undefined)
 const busy=!!work
 const notify=useCallback((msg:string)=>{
   setTip(msg); window.clearTimeout(timer.current);timer.current=window.setTimeout(()=>setTip(''),4600)
 },[])
 const phase=useCallback((s:Song):Phase=>s.error?'failed':phases[s.id]||results[s.id]?.status||'idle',[results,phases])
 const chosen=useMemo(()=>songs.filter(s=>selected.has(s.id)),[songs,selected])
 const runnable=chosen.filter(s=>!s.error)
 const shown=useMemo(()=>songs.filter(s=>(filter==='all'||(filter==='issue'?s.issue:filter===phase(s)))&&
   (!search||[s.name,s.tags.artist,s.tags.title,s.tags.album,s.tags.isrc,results[s.id]?.tags.title,results[s.id]?.tags.album,results[s.id]?.tags.artist].join(' ').toLowerCase().includes(search))),[search,songs,results,filter,phase])
 const pages=Math.max(1,Math.ceil(shown.length/pageSize))
 const index=Math.min(page,pages-1)
 const visible=shown.slice(index*pageSize,index*pageSize+pageSize)
 const song=visible.find(s=>s.id===focus)||visible[0]
 const allShown=shown.length>0&&shown.every(s=>selected.has(s.id))
 const someShown=shown.some(s=>selected.has(s.id))
 const remaining=Object.keys(phases).length
 const querying=work==='query'||work==='stop'
 const finished=songs.reduce((n,s)=>n+(results[s.id]?1:0),0)
 const writtenTotal=songs.reduce((n,s)=>n+(results[s.id]?.write_receipt?.written?1:0),0)
 const picker=useCallback(async(folder:boolean,dropped:string[]=[])=>{
    if(work||prefs)return
    if(!isDesktop){notify('请在 ID3 Agent 桌面应用中导入音乐');return}
    setWork('scan');setMenu(false)
    try{
      const scan=await invoke<Scan|null>('import_music',{folder,recursive:nested,dropped})
      if(!scan)return
      if(!scan.songs.length){notify('未找到 MP3 文件'+(scan.skipped?'，有目录无法访问':''));return}
      const paths=new Set(scan.songs.map(s=>s.path))
      const byPath=new Map(songs.map(s=>[s.path,s]))
      const imported=new Set(scan.songs.map(s=>s.id))
      const old=songs.filter(s=>paths.has(s.path)&&!imported.has(s.id))
      const staleResultIds=new Set<string>(old.map(s=>s.id))
      for(const s of scan.songs){
        const prev=byPath.get(s.path)
        if(prev&&prev.stamp!==s.stamp)staleResultIds.add(s.id)
        byPath.set(s.path,s)
      }
      if(old.length)await invoke('forget',{ids:old.map(s=>s.id)})
      if(staleResultIds.size){
        setResults(r=>{const next={...r};for(const id of staleResultIds)delete next[id];return next})
      }
      setSongs([...byPath.values()])
      setSelected(new Set(scan.songs.map(s=>s.id)))
      setFocus(scan.songs[0].id)
      setPage(Math.floor([...byPath.keys()].indexOf(scan.songs[0].path)/pageSize))
      setFilter('all');setQ('')
      notify('已读取并选中 '+scan.songs.length+' 首'+(scan.skipped?' · 跳过 '+scan.skipped+' 个不可访问项':''))
    }catch(e){notify(String(e))}finally{setWork('')}
 },[songs,nested,work,prefs,notify])
 const initialPicker=useRef(picker)
 useEffect(()=>{if(isDesktop)void invoke<string[]>('startup_paths').then(paths=>{
   if(paths.length)void initialPicker.current(false,paths)
 }).catch(e=>notify(String(e)))},[notify])
 useEffect(()=>{
   if(!isDesktop)return
   const off=getCurrentWebview().onDragDropEvent(({payload:p})=>{
     setDrag(!busy&&!prefs&&(p.type==='enter'||p.type==='over'))
     if(p.type==='drop')void picker(false,p.paths)
   })
   return ()=>{void off.then(fn=>fn())}
 },[picker,busy,prefs])
 useEffect(()=>{
    function key(e:KeyboardEvent){if(e.key==='Escape'){setPrefs(false);setMenu(false);setTip('')}}
    window.addEventListener('keydown',key)
    return ()=>window.removeEventListener('keydown',key)
 },[])
 async function run(list:Song[],refresh=false){
    if(busy||!list.length)return
    setWork('query');setTotal(list.length);setMenu(false);setTip('')
    const ids=list.map(s=>s.id)
    setPhases(Object.fromEntries(ids.map(id=>[id,'queued' as const])))
    const updates=new Channel<Update>()
    let count=0
    let wrote=0
    updates.onmessage=({id,result,song:updatedSong})=>{
       if(updatedSong){
         setSongs(prev=>prev.map(s=>s.id===id?updatedSong:s))
       }
       if(result){
         count++
         if(result.write_receipt?.written)wrote++
         setResults(prev=>({...prev,[id]:result}))
       }
       setPhases(p=>{const next={...p};if(result)delete next[id];else next[id]='running';return next})
    }
    try{
        await invoke('resolve_batch',{ids,settings,updates,refresh})
        const writeMsg=settings.auto_write?` · 自动写入 ${wrote} 首`:''
        notify((count===ids.length?'处理完成':'已停止')+` · 已识别 ${count} / ${ids.length} 首${writeMsg}`)
    }catch(e){notify(String(e))}finally{setPhases({});setWork('')}
 }
 async function stop(){
    setWork('stop')
    try{await invoke('cancel_batch')}catch(e){notify(String(e));setWork('query')}
 }
 function toggle(ids:string[],check:boolean){
   setSelected(prev=>{const set=new Set(prev);for(const id of ids)if(check)set.add(id);else set.delete(id);return set})
 }
 async function remove(){
    if(busy)return
    try{await invoke('forget',{ids:[...selected]})}catch(e){notify(String(e));return}
    setSongs(songs.filter(s=>!selected.has(s.id)))
    setResults(prev=>{const next={...prev};for(const id of selected)delete next[id];return next})
    setSelected(new Set());setPage(0);setMenu(false)
    notify('已从列表移除所选条目')
 }
 async function exportFile(format:string){
    setMenu(false);setWork('export')
    try{
        const path=await invoke<string|null>('export_report',{format,rows:chosen.map(song=>({song,result:results[song.id]||null}))})
        if(path)notify('已导出 '+chosen.length+' 首 · '+path)
    }catch(e){notify(String(e))}finally{setWork('')}
 }
 const addButtons=<><button disabled={busy} className={songs.length?'':'primary'} onClick={()=>picker(true)}><FolderOpen/>选择目录</button>
    <button disabled={busy} onClick={()=>picker(false)}><FilePlus2/>添加歌曲</button></>
 return <main onClick={()=>{if(menu)setMenu(false)}}>
  <header>
    <div className="brand"><img src={icon} alt=""/>ID3 <strong>Agent</strong></div>
    <div className="divider"/>
    <span className="caption">全量 ID3 多路识别与自动写入工作台</span>
    <div className="grow"/>
    {!!songs.length&&<div className="add">{addButtons}</div>}
    <label className="recursive"><input type="checkbox" checked={nested} disabled={busy} onChange={e=>setNested(e.target.checked)}/>包含子目录</label>
    <button className="icon" aria-label="识别设置" title="识别设置" disabled={busy} onClick={()=>setPrefs(true)}><Settings2/></button>
  </header>
  {!songs.length?<div className="start">
    <div className="drop">
     <div className="sleeves" aria-hidden><div className="vinyl"/><div className="cover"><div>SONIC<br/>ARCHIVE</div><i>33⅓</i><AudioLines/></div></div>
     <h1>{work==='scan'?'正在读取音乐…':'添加你的音乐'}</h1>
     <p>将 MP3 文件或文件夹拖到这里，系统将多路识别并自动把最高权重的完整 ID3 写入音频文件。</p>
     <div className="add">{addButtons}</div>
    </div>
    <div className="steps"><span><Music2/>解析全量 ID3 帧</span><ChevronRight/><span><ScanSearch/>双声纹 + ID 枢纽核验</span><ChevronRight/><span><Sparkles/>最高权重自动写入文件</span></div>
  </div>:<div className="body">
    <section className="library">
      <div className="tools">
        <h1>歌曲列表 <span>{songs.length}</span></h1>
        <div className="grow"/>
        <label className="search"><Search/><input value={q} placeholder="搜索歌曲、艺人、专辑或 ISRC" onChange={e=>{setQ(e.target.value);setPage(0)}}/>{q&&<button className="icon" aria-label="清除搜索" onClick={()=>setQ('')}><X/></button>}</label>
        <label className="filter"><ListFilter/><select aria-label="筛选歌曲" value={filter} onChange={e=>{setPage(0);setFilter(e.target.value)}}>{Object.entries(filters).map(([key,t])=><option value={key} key={key}>{t}</option>)}</select><ChevronDown/></label>
      </div>
      <div className="row headings">
        <input aria-label="选择全部筛选结果" disabled={busy||!shown.length} type="checkbox" ref={el=>{if(el)el.indeterminate=someShown&&!allShown}} checked={allShown} onChange={()=>toggle(shown.map(s=>s.id),!allShown)}/>
        <span>歌曲 / 文件名</span><span>艺人</span><span className="album">专辑</span><span>时长</span><span>状态</span>
      </div>
      <div className="rows" key={index+'-'+filter+'-'+search}>
        {visible.map(s=>{
          const status=phase(s),res=results[s.id],t=res?.tags
          const coverSrc=s.cover?.data_url||res?.cover_data_url
          const wrote=res?.write_receipt?.written
          return <div key={s.id} tabIndex={0} role="button" aria-label={s.name} className={'row track '+(s.id===song?.id?'active':'')} onClick={()=>setFocus(s.id)} onKeyDown={e=>{if(e.target===e.currentTarget&&e.key==='Enter')setFocus(s.id)}}>
            <input aria-label={'选择 '+s.name} type="checkbox" disabled={busy} checked={selected.has(s.id)} onClick={e=>e.stopPropagation()} onChange={e=>toggle([s.id],e.target.checked)}/>
            <div className="trackname"><Art seed={s.name.charCodeAt(0)} src={coverSrc}/><div><b title={s.tags.title||t?.title||s.name}>{s.tags.title||t?.title||s.name}</b><small title={s.path}>{s.name}{wrote?' · 已写入 ID3v'+s.version:''}</small></div></div>
            <span>{s.tags.artist||t?.artist||'—'}</span><span className="album" title={s.tags.album||t?.album}>{s.tags.album||t?.album||'—'}</span>
            <span className="time">{duration(s.duration)}</span>
            <span className={'pill '+status}>{status==='running'?<LoaderCircle className="spin"/>:<i/>}{statuses[status]}</span>
          </div>
        })}
        {!visible.length&&<div className="waiting"><Search size={34}/><b>没有符合条件的歌曲</b><button onClick={()=>{setFilter('all');setQ('')}}>重置筛选</button></div>}
      </div>
      {pages>1&&<div className="pager"><button className="icon" disabled={!index} aria-label="上一页" onClick={()=>{setPage(index-1);setFocus('')}}><ChevronLeft/></button>{index+1} / {pages}<button className="icon" disabled={index+1===pages} aria-label="下一页" onClick={()=>{setPage(index+1);setFocus('')}}><ChevronRight/></button></div>}
      <div className="actions">
        {querying?<><span className="progressText"><LoaderCircle className="spin"/>已处理 {total-remaining} / {total} 首</span><progress value={total-remaining} max={total}/><button onClick={stop} disabled={work==='stop'}><Square/>{work==='stop'?'停止中':'停止'}</button></>:<>
         <span>已选 <b>{chosen.length}</b> 首</span>
         <button className="icon" title="仅从列表移除所选" aria-label="移出列表" onClick={remove} disabled={!chosen.length||busy}><Trash2/></button>
         <div className="grow"/>
         <div className="popup"><button disabled={busy||!chosen.length} onClick={e=>{e.stopPropagation();setMenu(!menu)}}><ArrowDownToLine/>导出<ChevronDown/></button>
           {menu&&<div className="menu"><button onClick={()=>exportFile('csv')}>CSV 表格</button><button onClick={()=>exportFile('json')}>JSON 含依据</button></div>}</div>
         <button disabled={busy||!runnable.length} className="primary" onClick={()=>run(runnable)}><ScanSearch/>{settings.auto_write?'识别并写入 ID3':'获取 ID3'}{runnable.length?' ('+runnable.length+')':''}</button>
        </>}
      </div>
    </section>
    {song?<Inspector key={song.id} song={song} result={results[song.id]} autoWrite={settings.auto_write} locked={busy} lookup={()=>run([song],true)} restore={async()=>{
      if(!isDesktop||busy)return
      setWork('scan')
      try{
        const restored=await invoke<Song>('restore_backup',{id:song.id})
        setSongs(list=>list.map(x=>x.id===restored.id?restored:x))
        setResults(r=>{const next={...r};delete next[restored.id];return next})
        notify('已恢复写入前的原 ID3 标签与封面')
      }catch(e){notify(String(e))}finally{setWork('')}
    }}/>:<aside className="inspector waiting"><Disc3 size={36}/>暂无选中歌曲</aside>}
  </div>}
  <div className="bottom">
    <span><ShieldCheck/>{settings.auto_write?(settings.save_as_new?`另存为新文件 · ID3v${settings.id3_v23?'2.3':'2.4'}（原文件不变）`:`自动最高权重写入 · ID3v${settings.id3_v23?'2.3':'2.4'}（备份保护）`):'只读预览模式 · 不修改原文件'}{settings.fill_missing_only?' · 仅补缺':''}{settings.locked_fields.length?` · 锁定 ${settings.locked_fields.length} 项`:''}</span>
    {work==='scan'?<span><LoaderCircle className="spin"/>读取中</span>:songs.length>0?<span>已识别 {finished} / {songs.length} 首{writtenTotal?` · 已写入 ${writtenTotal} 首`:''}</span>:null}
    {songs.some(s=>s.error)&&<span className="bad"><TriangleAlert/>读取失败 {songs.filter(s=>s.error).length} 首</span>}
    <div className="grow"/><span>iTunes {settings.country} · MB/ISRC · Deezer{settings.spotify?' · SpotAPI-Rust':''}{settings.youtube_clean?' · YouTube+免Key搜索':''}{settings.fetch_cover?' · CAA封面':''}{settings.fetch_lyrics?' · LRCLIB歌词':''}{settings.lookup?(settings.acoustid||caps[0]?' · AcoustID':' · 指纹本地'):''}{settings.shazam?` · ShazamIO-Rust (${settings.shazam_seconds}s×${settings.shazam_windows})`:''}{settings.model?` · ${settings.model}${settings.llm_web_search?' (联网)':''}`:''}</span>
  </div>
  {drag&&<div className="drop-mask"><FolderOpen/>松开以添加音乐</div>}
  {tip&&<div className="toast" role="status">{tip}<button className="icon" onClick={()=>setTip('')} aria-label="关闭提示"><X/></button></div>}
  {prefs&&<Preferences cfg={settings} caps={caps} llmEnv={llmEnv} spotifyEnv={spotifyEnv} defaultOutputDir={defaultOutDir} pickOutputDir={isDesktop?async()=>{try{return await invoke<string|null>('pick_output_dir')}catch{return null}}:undefined} close={()=>setPrefs(false)} save={s=>{
     localStorage.setItem('lookup',String(s.lookup));localStorage.setItem('shazam',String(s.shazam))
     localStorage.setItem('shazam_seconds',String(s.shazam_seconds));localStorage.setItem('shazam_windows',String(s.shazam_windows));localStorage.setItem('shazam_max_skew',String(s.shazam_max_skew))
     localStorage.setItem('auto_write',String(s.auto_write));localStorage.setItem('id3_v23',String(s.id3_v23))
     localStorage.setItem('fetch_cover',String(s.fetch_cover));localStorage.setItem('fetch_lyrics',String(s.fetch_lyrics))
     localStorage.setItem('discoveryMode',s.discovery_mode);localStorage.setItem('youtubeClean',String(s.youtube_clean));localStorage.setItem('spotifyEnabled',String(s.spotify))
     localStorage.setItem('llmWebSearch',String(s.llm_web_search))
     localStorage.setItem('autoRename',String(s.auto_rename));localStorage.setItem('renamePattern',s.rename_pattern)
     localStorage.setItem('saveAsNew',String(s.save_as_new));localStorage.setItem('saveOutputDir',s.save_output_dir)
     localStorage.setItem('saveToSubfolder',String(s.save_to_subfolder));localStorage.setItem('subfolderBy',s.subfolder_by)
     localStorage.setItem('fillMissingOnly',String(s.fill_missing_only));localStorage.setItem('lockedFields',JSON.stringify(s.locked_fields))
     localStorage.setItem('groq','false')
     if(!s.llm_base&&!s.model){localStorage.setItem('llmExplicitOff','true')}else{localStorage.removeItem('llmExplicitOff')}
     localStorage.setItem('model',s.model);localStorage.setItem('modelBase',s.llm_base);localStorage.setItem('region',s.country)
     setSettings({...s,groq:false,groq_key:''});setPrefs(false);notify('设置已保存，将在下次识别时生效')
  }}/>}
 </main>
}
createRoot(document.getElementById('root')!).render(<App/>)
