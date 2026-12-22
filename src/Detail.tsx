import {useEffect, useMemo, useState} from 'react'
import {ChevronDown, Files, Disc3, TriangleAlert, ScanSearch, ListMusic, CircleCheck, Info, X, Scale, Sparkles, Image as ImageIcon, FileText, Database, RotateCcw, AudioLines, Shuffle, Settings2, FolderOutput, Tag, Pencil, Save, Undo2, Trash2, Lock, Layers} from 'lucide-react'
import {
  duration, formatBytes, coreFields, releaseFields, creditFields, idFields, frameCodeMap,
  DEFAULT_LLM_BASE, DEFAULT_LLM_MODEL, DEFAULT_LLM_KEY,
  GROQ_DEFAULT_BASE, GROQ_DEFAULT_MODEL,
  ACOUSTID_KEY_POOL, pickRandomAcoustidKey,
  RENAME_PATTERNS, SUBFOLDER_MODES, LOCKABLE_FIELDS, BATCH_EDIT_FIELDS, previewRename,
  type Song, type ResultData, type Settings, type Tags, type FieldDecision, type SubfolderMode,
  type SingleDraft, type CoverPick
} from './types'

const fpLabel:Record<string,string>={missing_key:'仅本地 · 缺少应用密钥',disabled:'仅本地',error:'失败',no_match:'无命中',no_supported_recording:'无可用录音关联',candidates:'有录音候选'}
const shazamLabel:Record<string,string>={
  matched:'声纹命中',no_match:'无命中',skew_rejected:'偏斜超阈值已过滤',multi_track_mix:'混音/节目片段已拦截',
  skipped_short:'音频过短已跳过',skipped_silence:'静音已跳过',
  disabled:'已关闭',rate_limited:'触发限流',error:'调用失败'
}
const winnerLabel:Record<string,string>={consensus:'多路径一致融合',primary:'采纳主识别路径',shazam_rust:'采纳 Rust ShazamIO 路径',semantic_yt_llm:'采纳 YouTube + LLM 语义清洗',none:'均未采纳'}
const semanticLabel:Record<string,string>={matched:'清洗命中',early_cancelled:'声纹已锁定 · 自动早停',skipped:'已跳过',no_match:'未命中',error:'异常'}
const agreementLabel:Record<string,string>={agree:'一致印证',single_path:'单路命中',conflict_resolved:'冲突已裁决',conflict_unresolved:'冲突未解',none:'无有效方案'}
const schemeStatusLabel:Record<string,string>={matched:'已匹配',partial:'部分匹配',unresolved:'未确定',skipped:'已跳过',disabled:'已关闭',failed:'失败'}
const actionLabel:Record<string,string>={added:'新增写入',updated:'高权重更新',unchanged:'与原值一致',kept_local:'保留原值',empty:'无数据'}

export function Art({seed=1,src}:{seed?:number;src?:string}){
 if(src){
   return <div className="art has-img"><img src={src} alt="专辑封面" loading="lazy"/></div>
 }
 return <div aria-hidden className={'art pal'+seed%6}><span/><i/><b/></div>
}

const sections: {title:string; map:Record<string,string>; alwaysShow?:boolean}[] = [
  {title:'核心曲目与专辑信息', map:coreFields, alwaysShow:true},
  {title:'发行、版权与目录编码', map:releaseFields, alwaysShow:true},
  {title:'创作、演职与音频属性', map:creditFields},
  {title:'权威数据库唯一标识 (UUID / Key)', map:idFields},
]

function formatDecisionValue(field:string, value:string, emptyFallback:string){
 if(!value)return emptyFallback
 if(field==='lyrics')return `(${value.split('\n').length} 行歌词)`
 return value
}

export function Inspector({
  song, result, autoWrite, lookup, restore, locked,
  draft, onDraftChange, onSaveManual, pickCover
}:{
  song:Song;
  result?:ResultData;
  autoWrite:boolean;
  lookup:()=>void;
  restore?:()=>void;
  locked:boolean;
  draft?:SingleDraft|null;
  onDraftChange?:(d:SingleDraft|null)=>void;
  onSaveManual?:()=>void;
  pickCover?:()=>Promise<CoverPick|null>;
}){
 const [tab,setTab]=useState<'all'|'weights'|'source'>('all')
 const [showEmpty,setShowEmpty]=useState(false)
 const [editingKey,setEditingKey]=useState<keyof Tags|null>(null)
 const [editingLyrics,setEditingLyrics]=useState(false)

 // Strictly exit edit mode whenever matching/batch lock turns on or song switches
 useEffect(()=>{
   if(locked){
     setEditingKey(null)
     setEditingLyrics(false)
   }
 },[locked])

 const activeDraft=draft&&draft.songId===song.id?draft:null
 const dirtyKeys=Object.keys(activeDraft?.patch||{}) as (keyof Tags)[]
 const dirtyCount=dirtyKeys.length+(activeDraft&&activeDraft.coverMode!=='keep'?1:0)
 const canEdit=!locked&&!song.error&&!!onDraftChange

 useEffect(()=>{
   if(!canEdit||dirtyCount===0||!onSaveManual)return
   const onKey=(e:KeyboardEvent)=>{
     if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='s'){
       e.preventDefault()
       onSaveManual()
     }
   }
   window.addEventListener('keydown',onKey)
   return ()=>window.removeEventListener('keydown',onKey)
 },[canEdit,dirtyCount,onSaveManual])

 const t=song.tags
 const trace=result?.research
 const sem=result?.semantic
 const anchor=result?.golden_anchor
 const sh=result?.shazam
 const adj=result?.adjudication
 const pivot=result?.pivot
 const wr=result?.write_receipt

 const baseValue=(k:keyof Tags)=>{
   const diskVal=t[k]
   const resolvedVal=!wr?.written?result?.tags[k]:''
   return diskVal||resolvedVal||''
 }
 const effectiveValue=(k:keyof Tags)=>{
   if(activeDraft&&k in activeDraft.patch)return activeDraft.patch[k]??''
   return baseValue(k)
 }
 const emitDraft=(nextPatch:Partial<Record<keyof Tags,string>>, nextCoverMode:'keep'|'replace'|'remove', nextPreview?:string, nextPath?:string, nextMeta?:string)=>{
   if(!onDraftChange)return
   if(Object.keys(nextPatch).length===0&&nextCoverMode==='keep'){
     onDraftChange(null)
   }else{
     onDraftChange({
       songId:song.id,
       patch:nextPatch,
       coverMode:nextCoverMode,
       coverPreview:nextPreview,
       coverPath:nextPath,
       coverMeta:nextMeta,
     })
   }
 }
 const setFieldDraft=(k:keyof Tags, value:string)=>{
   if(!canEdit)return
   const nextPatch:Partial<Record<keyof Tags,string>>={...(activeDraft?.patch||{})}
   const base=baseValue(k)
   if(value===base){
     delete nextPatch[k]
   }else{
     nextPatch[k]=value
   }
   emitDraft(
     nextPatch,
     activeDraft?.coverMode||'keep',
     activeDraft?.coverPreview,
     activeDraft?.coverPath,
     activeDraft?.coverMeta,
   )
 }
 const revertField=(k:keyof Tags)=>{
   if(!activeDraft)return
   const nextPatch:Partial<Record<keyof Tags,string>>={...activeDraft.patch}
   delete nextPatch[k]
   emitDraft(nextPatch,activeDraft.coverMode,activeDraft.coverPreview,activeDraft.coverPath,activeDraft.coverMeta)
 }
 const setCoverDraft=(mode:'keep'|'replace'|'remove', preview?:string, path?:string, meta?:string)=>{
   if(!canEdit)return
   emitDraft({...(activeDraft?.patch||{})},mode,preview,path,meta)
 }

 const baseCoverSrc=song.cover?.data_url||result?.cover_data_url
 const coverSrc=activeDraft?.coverMode==='remove'
   ? undefined
   : activeDraft?.coverMode==='replace'
     ? activeDraft.coverPreview
     : baseCoverSrc
 const lyricsText=effectiveValue('lyrics')
 const lyricsDirty=!!(activeDraft&&'lyrics' in activeDraft.patch)
 const summaryTitle=effectiveValue('title')||song.name
 const summaryArtist=effectiveValue('artist')||'未知艺人'
 const summaryAlbum=effectiveValue('album')

 const decisionByField=useMemo(()=>{
   const m:Record<string,FieldDecision>={}
   for(const d of result?.field_decisions||[])m[d.field]=d
   return m
 },[result])

 const activeDecisionCount=useMemo(
   ()=>(result?.field_decisions||[]).filter(d=>d.weight>0).length,
   [result]
 )

 const renderStatusNotice=()=>{
   if(locked){
     return <div className="notice running"><Lock/>识别匹配进行中，标签与封面编辑已锁定</div>
   }
   if(dirtyCount>0){
     return <div className="notice partial"><Pencil/>已手动修改 {dirtyCount} 项（列表已实时预览），点击下方「保存写入文件」或按 Ctrl+S 落盘。</div>
   }
   if(song.error){
     return <div className="notice warn"><TriangleAlert/>{song.error}</div>
   }
   if(wr?.written){
     const extras=[
       wr.cover_written?'含封面':'',
       wr.lyrics_written?'含歌词':'',
       wr.backup_saved?'原标签与封面已备份':'',
       wr.renamed_to?`已重命名为 ${wr.renamed_to}`:'',
     ].filter(Boolean).join(' · ')
     if(wr.output_path){
       return <div className="notice matched"><CircleCheck/>已另存为新文件（原文件未改动）· ID3v{wr.id3_version} · 共 {wr.frames_written} 帧 · 输出至 {wr.output_path}</div>
     }
     return <div className="notice matched"><CircleCheck/>已写入音频文件 · ID3v{wr.id3_version} · 共 {wr.frames_written} 帧（更新 {wr.fields_updated} 项{extras?` · ${extras}`:''}）</div>
   }
   if(wr?.status==='error'){
     return <div className="notice failed"><TriangleAlert/>写入失败 · {wr.error}</div>
   }
   if(result){
     return <div className={'notice '+result.status}>{result.status==='matched'?<CircleCheck/>:<Info/>}{result.reason}</div>
   }
   if(song.issue){
     const extra=song.issue==='曲号异常'?'，原标签中曲号不是有效数字':''
     return <div className="notice warn"><TriangleAlert/>{song.issue}{extra}</div>
   }
   return null
 }

 const lookupButtonLabel=()=>{
   if(result)return autoWrite?'重新识别并写入此曲':'重新获取此曲'
   return autoWrite?'识别并自动写入此曲':'仅获取此曲'
 }

 return <aside className="inspector">
  <div className="summary">
   <Art seed={song.name.charCodeAt(0)} src={coverSrc}/>
   <div>
    <h2 title={summaryTitle}>{summaryTitle}</h2>
    <p>{summaryArtist}{summaryAlbum?' · '+summaryAlbum:''}</p>
    <small>
      MP3 · {duration(song.duration)}
      {song.bitrate?` · ${song.bitrate} kbps`:''}
      {song.rate?` · ${(song.rate/1000).toFixed(1)} kHz`:''}
      {song.channels?` · ${song.channels}ch`:''}
      {song.file_size?` · ${formatBytes(song.file_size)}`:''}
      {song.version?` · ID3v${song.version} (${song.frame_count}帧)`:' · 无 ID3'}
    </small>
   </div>
  </div>

  <div className="tabs">
   <button className={tab==='all'?'on':''} onClick={()=>setTab('all')}><ListMusic/>全部 ID3 ({song.frame_count||0})</button>
   <button className={tab==='weights'?'on':''} onClick={()=>setTab('weights')}><Sparkles/>权重决策 {activeDecisionCount?`(${activeDecisionCount})`:''}</button>
   <button className={tab==='source'?'on':''} onClick={()=>setTab('source')}><Files/>识别依据 {result?.evidence.length?`(${result.evidence.length})`:''}</button>
  </div>

  <div className="inspect-scroll">
  {tab==='all'&&<>
   {renderStatusNotice()}

   {/* Embedded Cover Art Card (APIC) */}
   <div className={'id3-card'+(activeDraft&&activeDraft.coverMode!=='keep'?' card-dirty':'')}>
    <div className="id3-card-head">
      <span><ImageIcon/>内嵌封面 (APIC)</span>
      <div className="card-actions">
        {canEdit&&pickCover&&(
          <button type="button" className="mini-btn" onClick={async()=>{
            const picked=await pickCover()
            if(picked)setCoverDraft('replace',picked.data_url,picked.path,`${picked.mime} · ${formatBytes(picked.bytes)}`)
          }}>更换封面</button>
        )}
        {canEdit&&(coverSrc||song.cover?.present)&&(
          <button type="button" className="mini-btn danger" onClick={()=>setCoverDraft('remove')}>移除</button>
        )}
        {canEdit&&activeDraft&&activeDraft.coverMode!=='keep'&&(
          <button type="button" className="mini-btn" onClick={()=>setCoverDraft('keep')}>撤销</button>
        )}
      </div>
    </div>
    {decisionByField.cover&&decisionByField.cover.weight>0&&(!activeDraft||activeDraft.coverMode==='keep')&&(
      <div className="cover-tier"><em className={'tier-badge '+decisionByField.cover.tier}>{decisionByField.cover.tier} · 权重 {decisionByField.cover.weight} · {decisionByField.cover.source}</em></div>
    )}
    {coverSrc?<div className="cover-box">
      <img src={coverSrc} alt="内嵌专辑封面"/>
      <div className="cover-meta">
        <b>{activeDraft?.coverMode==='replace'?(activeDraft.coverMeta||'已选新封面（待保存）'):(song.cover?.present?`${song.cover.width?song.cover.width+'×'+song.cover.height+' · ':''}${song.cover.mime}`:(pivot?.cover_source||'候选封面'))}</b>
        {activeDraft?.coverMode==='replace'
          ? <span>状态 · 手动替换封面（点击底部「保存写入文件」落盘）</span>
          : <>
              <span>大小 · {formatBytes(song.cover?.bytes||pivot?.cover_bytes||0)}</span>
              <span>类型 · {song.cover?.pic_type||'CoverFront'}</span>
              <span>状态 · {song.cover?.present?'已内嵌于 MP3 文件':'预览（待写入）'}</span>
            </>}
      </div>
    </div>:<p className="muted-line">{activeDraft?.coverMode==='remove'?'封面已标记移除（保存后将从音频文件删除 APIC 帧）':'当前音频文件未内嵌 APIC 封面图片'}</p>}
   </div>

   <div className="section-toolbar">
     <span>文件结构化 ID3 字段{canEdit?' · 点击任意项修改':''}</span>
     <button type="button" className="mini-btn" onClick={()=>setShowEmpty(!showEmpty)}>
       {showEmpty?'隐藏空白字段':'显示全部 34 项（含空槽位）'}
     </button>
   </div>

   {/* All 4 Structured ID3 Tag Groups (Click-to-Edit) */}
   {sections.map(sec=>{
     const entries=Object.entries(sec.map) as [keyof Tags,string][]
     const visibleEntries=entries.filter(([k])=>{
       const val=effectiveValue(k)
       const isDirty=!!(activeDraft&&k in activeDraft.patch)
       return showEmpty||isDirty||(sec.alwaysShow&&['title','artist','album','album_artist','track','disc','date','genre','isrc'].includes(k))||!!val
     })
     if(!visibleEntries.length)return null
     return <div className="id3-group" key={sec.title}>
       <div className="group-head">{sec.title}</div>
       {visibleEntries.map(([k,label])=>{
         const baseVal=baseValue(k)
         const displayVal=effectiveValue(k)
         const isDirty=!!(activeDraft&&k in activeDraft.patch)
         const isEditing=canEdit&&editingKey===k
         const dec=decisionByField[k]
         const prevVal=isDirty?baseVal:result?.before_tags?.[k]
         const changed=isDirty||(dec&&(dec.action==='added'||dec.action==='updated'))
         return <div key={k} className={'id3-row'+(changed?' changed':'')+(isDirty?' manual-dirty':'')}>
           <div className="id3-key">
             <code>{frameCodeMap[k]}</code>
             <span>{label}</span>
           </div>
           <div className="id3-val">
             {isEditing?(
               <div className="inline-edit-wrap">
                 <input
                   className="inline-edit"
                   autoFocus
                   value={displayVal}
                   placeholder={`输入${label}（留空表示清除）`}
                   onChange={e=>setFieldDraft(k,e.target.value)}
                   onBlur={()=>setEditingKey(null)}
                   onKeyDown={e=>{
                     if(e.key==='Enter'){e.preventDefault();setEditingKey(null)}
                     if(e.key==='Escape'){e.preventDefault();revertField(k);setEditingKey(null)}
                   }}
                 />
               </div>
             ):(
               <div
                 className={'id3-val-hit'+(canEdit?' editable':'')}
                 role={canEdit?'button':undefined}
                 tabIndex={canEdit?0:undefined}
                 title={canEdit?`点击修改「${label}」`:'匹配中不可修改'}
                 onClick={()=>{if(canEdit)setEditingKey(k)}}
                 onKeyDown={e=>{if(canEdit&&(e.key==='Enter'||e.key===' ')){e.preventDefault();setEditingKey(k)}}}
               >
                 <strong className={!displayVal?'empty':k==='track'&&song.issue==='曲号异常'?'bad':''}>
                   {displayVal||(isDirty?'（已清空）':'—')}
                 </strong>
                 {canEdit&&<Pencil className="edit-pen"/>}
               </div>
             )}
             {isDirty&&(
               <small className="prev-val dirty-bar">
                 <span>原值：{prevVal||'空'}</span>
                 <button type="button" className="link-undo" onClick={()=>revertField(k)} title="撤销此字段修改"><Undo2/>撤销</button>
               </small>
             )}
             {!isDirty&&changed&&prevVal&&prevVal!==displayVal&&<small className="prev-val">原值：{prevVal}</small>}
             {!isDirty&&dec&&dec.weight>0&&<small className="prov-line">
               <em className={'tier-badge '+dec.tier}>{dec.tier} · {dec.weight}</em>
               <span>{dec.source} · {actionLabel[dec.action]||dec.action}</span>
             </small>}
           </div>
         </div>
       })}
     </div>
   })}

   {/* Embedded Lyrics Card (USLT) */}
   <div className={'id3-card'+(lyricsDirty?' card-dirty':'')}>
    <div className="id3-card-head">
      <span><FileText/>内嵌歌词 (USLT) {lyricsText?`· ${lyricsText.split('\n').length} 行`:''}</span>
      <div className="card-actions">
        {canEdit&&(
          <button type="button" className="mini-btn" onClick={()=>setEditingLyrics(!editingLyrics)}>
            {editingLyrics?'完成编辑':'编辑歌词'}
          </button>
        )}
        {canEdit&&lyricsDirty&&(
          <button type="button" className="mini-btn" onClick={()=>{revertField('lyrics');setEditingLyrics(false)}}>撤销</button>
        )}
      </div>
    </div>
    {!lyricsDirty&&decisionByField.lyrics&&decisionByField.lyrics.weight>0&&(
      <div className="cover-tier"><em className={'tier-badge '+decisionByField.lyrics.tier}>{decisionByField.lyrics.tier} · 权重 {decisionByField.lyrics.weight} · {decisionByField.lyrics.source}</em></div>
    )}
    {editingLyrics&&canEdit?(
      <textarea
        className="lyrics-edit"
        rows={8}
        placeholder="粘贴或编辑 LRC 同步歌词 / 纯文本歌词（留空保存将清除 USLT 歌词帧）"
        value={lyricsText}
        onChange={e=>setFieldDraft('lyrics',e.target.value)}
      />
    ):(
      lyricsText?<pre className="lyrics-box">{lyricsText}</pre>:<p className="muted-line">{lyricsDirty?'歌词已标记清空（保存后删除 USLT 帧）':'当前音频文件未包含 USLT 内嵌歌词帧'}</p>
    )}
   </div>

   {/* Complete Raw Binary ID3 Frames Inspector */}
   <details className="evidence" open={song.raw_frames?.length>0}>
     <summary><Database/>文件底层全部原始 ID3 帧清单 ({song.raw_frames?.length||0} 帧)<ChevronDown/></summary>
     <p>
       容器标签头：{song.version?`ID3v${song.version}`:'无 ID3v2'}
       {song.has_id3v1?' · 含尾部 ID3v1（写入时自动清理防截断）':''}
       {song.has_ape?' · 含 APE 标签':''}
     </p>
     {song.raw_frames?.length?<div className="raw-frames">
       {song.raw_frames.map((f,idx)=><div className="raw-row" key={idx}>
         <div className="raw-head"><code>{f.id}</code><span>{f.label}</span>{f.subkey&&<em>{f.subkey}</em>}</div>
         <div className="raw-val">{f.value||'—'}</div>
       </div>)}
     </div>:<p>文件中没有任何原始 ID3 数据帧。</p>}
   </details>

   <div className="location"><b>文件路径</b><br/>{song.path}</div>
  </>}
  {tab==='weights'&&<>
   {!result?.field_decisions?.length?<div className="waiting"><Sparkles size={34}/><b>尚无权重决策记录</b><p>点击下方按钮运行识别，系统将对全部字段打分并将最高权重值直接写入音频文件。</p></div>:<>
    <div className="notice">
      <Info/>
      <div>
        <b>自动最高权重决策说明</b>：证据分为 E1（92–100，ID 双向互证）&gt; E2（80–91，声纹+目录核验）&gt; E3（66–79，权威目录/专项库）&gt; E4（45–58，有效本地原标签）；系统自动选取每项最高权重值写入文件，专辑元组保持原子一致。
      </div>
    </div>
    {result.field_decisions.filter(d=>d.weight>0||d.previous_value).map(d=>(
      <details className="evidence weight-item" key={d.field} open={d.action==='added'||d.action==='updated'}>
        <summary>
          <code>{d.frame_id}</code>
          <b>{d.label}</b>
          <em className={'tier-badge '+d.tier}>{d.tier} · 权重 {d.weight}</em>
          <ChevronDown/>
        </summary>
        <p><b>最终采用值：</b>{formatDecisionValue(d.field,d.value,'—')}</p>
        <p><b>写入前原值：</b>{formatDecisionValue(d.field,d.previous_value,'无')} · <b>动作：</b>{actionLabel[d.action]||d.action}</p>
        <p><b>胜出来源：</b>{d.source}</p>
        {d.candidates.length>1&&<div className="cand-weights">
          {d.candidates.map((c,i)=><div key={i} className="cand-w-row">
            <span className={'tier-badge '+c.tier}>{c.tier} · {c.weight}</span>
            <b>{c.source}</b>
            <span>{formatDecisionValue(d.field,c.value,'—')}</span>
          </div>)}
        </div>}
      </details>
    ))}
   </>}
  </>}
  {tab==='source'&&<>
    {!result?<div className="waiting"><ScanSearch size={34}/><b>暂无识别依据</b><p>运行识别后，可查看双路径提案、ID 枢纽互证、目录聚类与各来源候选。</p></div>:<>
     <div className="notice"><Info/>{result.reason}</div>
     {anchor&&<details className="evidence" open><summary><Sparkles/>阶段 2 · 黄金身份锚点（驱动 Stage 3 查库）<em className="good">{anchor.merged_cross_language?'跨语种融合':anchor.platform_fallback_used?'备选锚点回退':`${anchor.primary.confidence}分`}</em><ChevronDown/></summary>
        <b>{anchor.primary.title}{anchor.primary.artist?` · ${anchor.primary.artist}`:''}</b>
        <p>版本 · {anchor.primary.version||'original'}{anchor.primary.remixer?` · Remixer: ${anchor.primary.remixer}`:''} · 来源 {winnerLabel[anchor.primary.source_path]||anchor.primary.source_path}</p>
        {(anchor.primary.isrc||anchor.primary.spotify_track_id||anchor.primary.mb_recording_id)&&(
          <p>{anchor.primary.isrc?`ISRC ${anchor.primary.isrc}`:''}{anchor.primary.spotify_track_id?` · Spotify ID ${anchor.primary.spotify_track_id}`:''}{anchor.primary.mb_recording_id?` · MBID ${anchor.primary.mb_recording_id}`:''}</p>
        )}
        {anchor.runner_up&&<p>备选锚点 · {anchor.runner_up.title}{anchor.runner_up.artist?` - ${anchor.runner_up.artist}`:''}（{anchor.runner_up.source_path} · {anchor.runner_up.confidence}分）</p>}
        <p>决策依据 · {anchor.decision_basis}</p>
     </details>}
     {pivot&&<details className="evidence" open><summary><Sparkles/>阶段 3 · 多平台查库、ID 枢纽与发行锁定 · {pivot.e1_locked?'E1 双向锁定':'多源核验'}<ChevronDown/></summary>
        <p>ISRC 回查 · {pivot.isrc_queried||'无'} · E1 状态 {pivot.e1_locked?'已锁定':'未触发'}</p>
        {pivot.spotify&&<p>SpotAPI-Rust · [{pivot.spotify.status}{pivot.spotify.strategy?` / ${pivot.spotify.strategy}`:''}] {pivot.spotify.message}{pivot.spotify.operations?.length?` · 接口 ${pivot.spotify.operations.join(' + ')}`:''}</p>}
        {pivot.mb_recording_id&&<p>MB Recording · {pivot.mb_recording_id}{pivot.localized_artist?` · 官方地区艺人「${pivot.localized_artist}」`:''}</p>}
        {pivot.mb_release_id&&<p>MB Album · {pivot.mb_release_id}</p>}
        {pivot.deezer_track_id&&<p>Deezer ISRC 互证 · #{pivot.deezer_track_id} · {pivot.deezer_title} ({pivot.deezer_album||'单曲'})</p>}
        <p>发行版加权距离 d = {pivot.distance_score.toFixed(4)} · 次优分差 margin = {pivot.margin_score.toFixed(4)}{pivot.cluster_siblings>1?` · 同目录 ${pivot.cluster_siblings} 首聚类${pivot.cluster_album?' ('+pivot.cluster_album+')':''}`:''}</p>
        {(pivot.cover_source||pivot.lyrics_source)&&<p>封面源 · {pivot.cover_source||'无'} · 歌词源 · {pivot.lyrics_source||'无'}{pivot.lyrics_synced?' (时间戳同步)':''}</p>}
     </details>}
     {adj&&<details className="evidence" open><summary><Scale/>Agent 路径裁决 · {winnerLabel[adj.winner]||adj.winner} <em className={adj.winner!=='none'?'good':''}>{agreementLabel[adj.agreement]||adj.agreement}</em><ChevronDown/></summary>
        <p>{adj.summary}</p>
        <p>裁决方式 · {adj.llm_used?'LLM Agent 辅助裁决 + Rust 规则复核':'Rust 确定性规则裁决'}{adj.llm_request_id?' · 请求 '+adj.llm_request_id:''}</p>
        <div className="schemes">
          {adj.schemes.map(sc=><div className="scheme" key={sc.path_id}>
            <div className="scheme-head"><b>{sc.label}</b><span className={'pill '+sc.status}>{schemeStatusLabel[sc.status]||sc.status}{sc.confidence?` · ${sc.confidence}`:''}</span></div>
            <p>{sc.tags.title?`${sc.tags.title}${sc.tags.artist?' · '+sc.tags.artist:''}${sc.tags.album?' · '+sc.tags.album:''}`:'无可用曲目提案'}</p>
            <p>{sc.reason}</p>
          </div>)}
        </div>
     </details>}
     <div className="notes">{result.notes.map((x,i)=><div key={i}>{x}</div>)}</div>
     {result.fingerprint&&<details className="evidence"><summary><Disc3/>路径 1 · AcoustID · {fpLabel[result.fingerprint.status]||result.fingerprint.status}<ChevronDown/></summary>
        <p>最高分 {result.fingerprint.top_score?.toFixed(3)||'—'} · 匹配 {result.fingerprint.matches} · 录音 {result.fingerprint.recordings}</p>
        <p>音频总时长 {result.fingerprint.seconds} 秒 · 指纹摘要 {result.fingerprint.sha256}</p>
        {result.fingerprint.ids.map(id=><div className="link" key={id}>https://acoustid.org/track/{id}</div>)}
        {result.fingerprint.message&&<p>{result.fingerprint.message}</p>}
     </details>}
     {sh&&<details className="evidence" open={sh.status==='matched'||sh.status==='error'||sh.status==='rate_limited'}><summary><Disc3/>路径 2 · Rust ShazamIO · {shazamLabel[sh.status]||sh.status}<ChevronDown/></summary>
        {sh.title&&<b>{sh.title}{sh.artist?' · '+sh.artist:''}</b>}
        <p>Track Key {sh.track_key||'—'} · 窗口 {sh.windows_probed} · 共识 {sh.consensus_votes} · 签名 {sh.signature_ms} ms</p>
        <p>time skew {sh.time_skew.toFixed(5)} · frequency skew {sh.frequency_skew.toFixed(5)}{sh.best_offset_ms?` · 窗口起点 ${duration(sh.best_offset_ms)}`:''}</p>
        {(sh.album||sh.released||sh.label)&&<p>专辑 {sh.album||'—'} · 发行 {sh.released||'—'}{sh.label?' · 厂牌 '+sh.label:''}</p>}
        {(sh.genre||sh.isrc)&&<p>流派 {sh.genre||'—'} · ISRC {sh.isrc||'—'}{sh.has_lyrics?` · 歌词 ${sh.lyrics_lines} 行`:''}</p>}
        {sh.url&&<div className="link">Shazam · {sh.url}</div>}
        {sh.apple_music_url&&<div className="link">Apple Music · {sh.apple_music_url}</div>}
        {sh.spotify_uri&&<div className="link">Spotify · {sh.spotify_uri}</div>}
        {sh.youtube_video_url&&<div className="link">YouTube ({sh.youtube_title||'视频'}) · {sh.youtube_video_url}</div>}
        {sh.providers.length>0&&<p>Providers · {sh.providers.map(p=>`${p.provider_type} (${p.caption})`).join(' / ')}</p>}
        {sh.skip_reason&&<p>说明 · {sh.skip_reason}</p>}
        {sh.error&&<p className="bad">错误 ({sh.error_kind||'error'}) · {sh.error}</p>}
        {sh.warnings.map((w,i)=><p key={i}>提示 · {w}</p>)}
        {sh.windows.length>0&&<details><summary>多窗口探测记录 ({sh.windows.length})</summary>
          {sh.windows.map(w=><p key={w.window_index}>
            #{w.window_index+1} @{duration(w.offset_ms)||'0:00'} · {w.signature_ms}ms · rms {w.rms.toFixed(3)} · {shazamLabel[w.status]||w.status}
            {w.title?` · ${w.title} - ${w.artist}`:''}
            {(w.time_skew||w.frequency_skew)?` · skew ${Math.max(Math.abs(w.time_skew),Math.abs(w.frequency_skew)).toFixed(5)}`:''}
            {w.rejected_reason?` · ${w.rejected_reason}`:''}
            {w.error?` · ${w.error}`:''}
          </p>)}
        </details>}
     </details>}
      {sem&&<details className="evidence" open={sem.status==='matched'}><summary><ScanSearch/>路径 C · YouTube + 免 Key 公开搜索 + LLM 清洗 · {semanticLabel[sem.status]||sem.status}<ChevronDown/></summary>
         {sem.cleaned_title&&<b>{sem.cleaned_title}{sem.cleaned_artist?` · ${sem.cleaned_artist}`:''}</b>}
         <p>{sem.reason||'—'}</p>
         {(sem.cleaned_version||sem.cleaned_remixer)&&<p>版本 · {sem.cleaned_version||'original'}{sem.cleaned_remixer?` · Remixer: ${sem.cleaned_remixer}`:''}</p>}
         {(sem.topic_label||sem.topic_composer||sem.topic_lyricist)&&<p>Topic 元数据 · {sem.topic_label?`厂牌 ${sem.topic_label}`:''}{sem.topic_composer?` · 作曲 ${sem.topic_composer}`:''}{sem.topic_lyricist?` · 作词 ${sem.topic_lyricist}`:''}</p>}
         {sem.llm_used&&<p>清洗模型 · {sem.llm_model}{sem.llm_request_id?` · ${sem.llm_request_id}`:''}</p>}
         {sem.youtube_hits.length>0&&<details><summary>YouTube 检索候选 ({sem.youtube_hits.length})</summary>
           {sem.youtube_hits.map(y=><p key={y.video_id}>{y.is_topic?'[Topic] ':''}{y.title} · {y.channel} · {duration(y.duration_ms)}</p>)}
         </details>}
         {!!sem.web_hits?.length&&<details><summary>免 Key 多源公开搜索线索 ({sem.web_hits.length})</summary>
           {sem.web_hits.map((w,idx)=><p key={idx}>[{w.source}] {w.artist?`${w.artist} - `:''}{w.title}{w.album?` · ${w.album}`:''}{w.duration_ms?` · ${duration(w.duration_ms)}`:''}</p>)}
         </details>}
      </details>}
      {trace&&<details className="evidence"><summary><ScanSearch/>路径 1 · 网页搜索 · {trace.pages.length} 条<ChevronDown/></summary>
        <b>{trace.model}</b><p>查询词 · {trace.queries.join(' / ')}</p>
        {trace.proposal&&<p>模型线索（待核实） · {trace.proposal.title} {trace.proposal.artist}</p>}
        {trace.source_checks.filter(x=>x.matched).map(x=><div key={x.url}><p>公共来源 · {x.source} · {x.title} · {x.duration_ms?duration(x.duration_ms):'无时长'}</p><div className="link">{x.url}</div></div>)}
        {trace.video_checks.map(v=><div key={v.url}><p>视频元数据 · {v.channel} · {duration(v.seconds*1000)} · 时长差 {(Math.abs(song.duration-v.seconds*1000)/1000).toFixed(3)} 秒</p><div className="link">{v.url}</div></div>)}
        <p>请求 ID · {trace.request_id}</p>
        <details><summary>查看来源列表</summary>{trace.pages.map(p=><div key={p.url}><p>{p.title}</p><div className="link">{p.url}</div></div>)}</details>
     </details>}
     {result.evidence.map((e,i)=><details className="evidence" key={i} open={i===0}>
       <summary><Disc3/>{e.source} <em className={e.rank?'good':''}>{e.rank?`候选 (${e.rank})`:'已排除'}</em><ChevronDown/></summary>
       <b>{e.tags.title} · {e.tags.artist}</b><p>{e.tags.album||'专辑未知'} · {duration(e.ms)}</p>
       <p>曲号 {e.tags.track||'—'} · 碟号 {e.tags.disc||'—'} · {e.tags.date||'日期未知'}</p>
       <p>{e.reason}</p><div className="link">{e.url}</div>
     </details>)}
    </>}
  </>}
  </div>
  <footer>
    {dirtyCount>0&&onDraftChange&&onSaveManual?(
      <>
        <button type="button" disabled={locked} onClick={()=>{setEditingKey(null);setEditingLyrics(false);onDraftChange(null)}}>
          <Undo2/>放弃修改
        </button>
        <button type="button" className="primary grow" disabled={locked} onClick={()=>{setEditingKey(null);setEditingLyrics(false);onSaveManual()}}>
          <Save/>保存写入文件 ({dirtyCount})
        </button>
      </>
    ):(
      <>
        {wr?.written&&wr?.backup_saved&&restore&&(
          <button type="button" disabled={locked} onClick={restore} title="恢复自动/手动写入前的原 ID3 标签与原封面">
            <RotateCcw/>回滚备份
          </button>
        )}
        <button className="wide" disabled={locked||!!song.error} onClick={lookup}>
          <ScanSearch/>{lookupButtonLabel()}
        </button>
      </>
    )}
  </footer>
 </aside>
}

export function BatchEditModal({
  songs, locked, close, pickCover, onSubmit
}:{
  songs:Song[];
  locked:boolean;
  close:()=>void;
  pickCover?:()=>Promise<CoverPick|null>;
  onSubmit:(opts:{
    fields:Record<string,string>;
    coverMode:'keep'|'replace'|'remove';
    coverPath:string;
    coverPreview?:string;
    autoTrackNumber:boolean;
    onlyFillEmpty:boolean;
  })=>Promise<void>;
}){
  // Compute initial uniform vs mixed values across selected songs (excluding song title)
  const initialSummary=useMemo(()=>{
    const out:Record<string,{mixed:boolean; value:string}>={}
    for(const f of BATCH_EDIT_FIELDS){
      const vals=songs.map(s=>(s.tags[f.key]||'').trim())
      const first=vals[0]||''
      const allSame=vals.every(v=>v===first)
      out[f.key]={mixed:!allSame, value:allSame?first:''}
    }
    return out
  },[songs])

  const [edits,setEdits]=useState<Record<string,string>>({})
  const [cleared,setCleared]=useState<Set<string>>(new Set())
  const [autoTrack,setAutoTrack]=useState(false)
  const [onlyEmpty,setOnlyEmpty]=useState(false)
  const [coverMode,setCoverMode]=useState<'keep'|'replace'|'remove'>('keep')
  const [coverPick,setCoverPick]=useState<CoverPick|null>(null)
  const [submitting,setSubmitting]=useState(false)

  const changedFieldCount=Object.keys(edits).length+cleared.size+(autoTrack?1:0)+(coverMode!=='keep'?1:0)

  async function handleSubmit(e:React.FormEvent){
    e.preventDefault()
    if(locked||submitting||changedFieldCount===0)return
    const fields:Record<string,string>={}
    for(const [k,v] of Object.entries(edits))fields[k]=v
    for(const k of cleared)fields[k]=''
    setSubmitting(true)
    try{
      await onSubmit({
        fields,
        coverMode,
        coverPath:coverPick?.path||'',
        coverPreview:coverPick?.data_url,
        autoTrackNumber:autoTrack,
        onlyFillEmpty:onlyEmpty,
      })
      close()
    }finally{
      setSubmitting(false)
    }
  }

  return <div className="shade" onMouseDown={e=>{if(e.target===e.currentTarget&&!submitting)close()}}>
    <form className="modal modal-batch" role="dialog" aria-modal aria-label="批量编辑 ID3" onSubmit={handleSubmit}>
      <div className="modal-head">
        <div className="modal-head-brand">
          <Layers/>
          <h2>批量编辑 ID3（已选 {songs.length} 首）</h2>
        </div>
        <button aria-label="关闭" type="button" className="icon" disabled={submitting} onClick={close}><X/></button>
      </div>

      <div className="batch-body">
        <div className="notice"><Info/>仅写入你改动或主动置空的字段，未动字段保持各曲原值；为防误覆盖，批量编辑已自动排除「歌曲名 (TIT2)」。</div>

        <div className="batch-grid">
          {BATCH_EDIT_FIELDS.map(f=>{
            const init=initialSummary[f.key]
            const isCleared=cleared.has(f.key)
            const isEdited=f.key in edits
            const displayVal=isCleared?'':(isEdited?edits[f.key]:init.value)
            const ph=isCleared?'<保存后将清空此字段>':(init.mixed?'<多项不同值 · 留空保持各自原值>':f.placeholder)
            return <div key={f.key} className={'batch-item'+(isCleared?' is-clear':isEdited?' is-dirty':'')}>
              <div className="batch-label">
                <span><code>{frameCodeMap[f.key]}</code> {f.label}</span>
                <button
                  type="button"
                  className={'mini-btn'+(isCleared?' danger':'')}
                  disabled={locked||submitting}
                  onClick={()=>{
                    const next=new Set(cleared)
                    if(next.has(f.key)){
                      next.delete(f.key)
                    }else{
                      next.add(f.key)
                      setEdits(prev=>{const c={...prev};delete c[f.key];return c})
                    }
                    setCleared(next)
                  }}
                >
                  {isCleared?'取消清空':'置空'}
                </button>
              </div>
              <input
                type="text"
                disabled={locked||submitting||isCleared}
                placeholder={ph}
                value={displayVal}
                onChange={e=>{
                  const v=e.target.value
                  setEdits(prev=>{
                    const next={...prev}
                    if(!init.mixed&&v===init.value){
                      delete next[f.key]
                    }else if(init.mixed&&v===''){
                      delete next[f.key]
                    }else{
                      next[f.key]=v
                    }
                    return next
                  })
                }}
              />
            </div>
          })}
        </div>

        <div className="batch-extras">
          <label className="pref-switch-line">
            <span className={'switch '+(autoTrack?'on':'')}>
              <input type="checkbox" disabled={locked||submitting} checked={autoTrack} onChange={e=>setAutoTrack(e.target.checked)}/>
              <i/>
            </span>
            <span>按当前列表顺序自动重编曲号（TRCK：1/{songs.length} … {songs.length}/{songs.length}）</span>
          </label>
          <label className="pref-switch-line">
            <span className={'switch '+(onlyEmpty?'on':'')}>
              <input type="checkbox" disabled={locked||submitting} checked={onlyEmpty} onChange={e=>setOnlyEmpty(e.target.checked)}/>
              <i/>
            </span>
            <span>仅填充对应字段为空的歌曲（不覆盖已有内容）</span>
          </label>
        </div>

        <div className="batch-cover">
          <span><b>统一专辑封面 (APIC)</b> · {coverMode==='keep'?'保持各曲原封面不变':coverMode==='remove'?'保存后将移除所有选中歌曲的封面':`已选新封面（${coverPick?.mime||''}）`}</span>
          <div className="card-actions">
            {pickCover&&(
              <button type="button" className="mini-btn" disabled={locked||submitting} onClick={async()=>{
                const picked=await pickCover()
                if(picked){setCoverPick(picked);setCoverMode('replace')}
              }}>选择新封面</button>
            )}
            <button type="button" className={'mini-btn'+(coverMode==='remove'?' danger':'')} disabled={locked||submitting} onClick={()=>{
              setCoverMode(coverMode==='remove'?'keep':'remove')
            }}>{coverMode==='remove'?'取消移除':'统一移除封面'}</button>
            {coverMode!=='keep'&&(
              <button type="button" className="mini-btn" disabled={locked||submitting} onClick={()=>{setCoverMode('keep');setCoverPick(null)}}>保持不变</button>
            )}
          </div>
        </div>
      </div>

      <footer>
        <span className="pref-foot-hint">{changedFieldCount?`将修改 ${changedFieldCount} 项并原子写入 ${songs.length} 首（写前自动备份）`:'请至少修改或置空 1 个字段'}</span>
        <div className="pref-foot-actions">
          <button type="button" disabled={submitting} onClick={close}>取消</button>
          <button className="primary" disabled={locked||submitting||changedFieldCount===0}>
            <Save/>{submitting?'写入中…':`批量写入 ${songs.length} 首`}
          </button>
        </div>
      </footer>
    </form>
  </div>
}

type LlmPreset = 'antdigital'|'off'|'groq'|'openai'|'deepseek'|'ollama'|'custom'

const llmPresets:Record<Exclude<LlmPreset,'off'|'custom'>,{base:string;model:string;webSearch:boolean;key?:string}> = {
  antdigital:{base:DEFAULT_LLM_BASE,model:DEFAULT_LLM_MODEL,webSearch:false,key:DEFAULT_LLM_KEY},
  groq:{base:GROQ_DEFAULT_BASE,model:GROQ_DEFAULT_MODEL,webSearch:true},
  openai:{base:'https://api.openai.com/v1',model:'gpt-4o-mini',webSearch:false},
  deepseek:{base:'https://api.deepseek.com/v1',model:'deepseek-chat',webSearch:false},
  ollama:{base:'http://127.0.0.1:11434/v1',model:'qwen2.5:7b',webSearch:false},
}

function detectPreset(s:Settings):LlmPreset{
  const base=s.llm_base.trim().replace(/\/+$/,'').toLowerCase()
  if(!base&&!s.model.trim()&&!s.key.trim()&&!s.brave.trim()&&!s.llm_web_search)return 'off'
  if(base===DEFAULT_LLM_BASE)return 'antdigital'
  if(base==='https://api.groq.com/openai/v1')return 'groq'
  if(base==='https://api.openai.com/v1')return 'openai'
  if(base==='https://api.deepseek.com/v1')return 'deepseek'
  if(base==='http://127.0.0.1:11434/v1'||base==='http://localhost:11434/v1')return 'ollama'
  return 'custom'
}

type PrefTabId = 'save'|'tags'|'media'|'audio'|'llm'

const prefTabs: {id:PrefTabId; label:string; icon:'save'|'tags'|'media'|'audio'|'llm'}[] = [
  {id:'save', label:'自定义保存', icon:'save'},
  {id:'tags', label:'标签与保护', icon:'tags'},
  {id:'media', label:'封面与歌词', icon:'media'},
  {id:'audio', label:'识别与声纹', icon:'audio'},
  {id:'llm', label:'LLM 模型层', icon:'llm'},
]

export function Preferences({
  cfg, close, save, llmEnv, caps, defaultOutputDir='', pickOutputDir
}:{
  cfg:Settings;
  close:()=>void;
  save:(s:Settings)=>void;
  llmEnv:boolean[];
  caps:boolean[];
  spotifyEnv?:boolean;
  defaultOutputDir?:string;
  pickOutputDir?:()=>Promise<string|null>;
}){
 const [draft,setDraft]=useState(cfg)
 const [error,setError]=useState('')
 const [activeTab,setActiveTab]=useState<PrefTabId>('save')
 const preset=detectPreset(draft)
 const isGroqHost=(()=>{
   try{return new URL(draft.llm_base).hostname.toLowerCase()==='api.groq.com'}catch{return false}
 })()
 const isAntDigitalHost=(()=>{
   try{return new URL(draft.llm_base).hostname.toLowerCase()==='maas-api.antdigital.com'}catch{return false}
 })()
 const envKeyPlaceholder=()=>{
   if(isAntDigitalHost){
     return '已内置默认 AntDigital API Key，留空也可直接使用'
   }
   if(isGroqHost){
     if(llmEnv[0])return '已检测到系统 GROQ_API_KEY，留空即可使用'
     if(llmEnv[1])return '已检测到系统 LLM_API_KEY，留空即可使用'
     return '请输入 Groq API Key'
   }
   if(llmEnv[1])return '已检测到系统 LLM_API_KEY，留空即可使用'
   if(llmEnv[2])return '已检测到系统 OPENAI_API_KEY，留空即可使用'
   return 'API Key（本机模型可留空）'
 }
 function applyPreset(next:LlmPreset){
   setError('')
   if(next==='off'){
     setDraft(d=>({...d,llm_base:'',model:'',key:'',groq:false,groq_key:'',llm_web_search:false,brave:''}))
     return
   }
   if(next==='custom'){
     setDraft(d=>{
       const nextKey=d.key===DEFAULT_LLM_KEY?'':d.key
       if(!d.llm_base&&!d.model){
         return {...d,llm_base:'https://',model:'',key:nextKey,groq:false,groq_key:''}
       }
       return {...d,key:nextKey,groq:false,groq_key:''}
     })
     return
   }
   const p=llmPresets[next]
   setDraft(d=>{
     const nextKey=p.key!==undefined?p.key:(d.key===DEFAULT_LLM_KEY?'':d.key)
     return {...d,llm_base:p.base,model:p.model,key:nextKey,llm_web_search:p.webSearch,groq:false,groq_key:''}
   })
 }
 function toggleLockField(fieldKey:string, locked:boolean){
   setDraft(d=>{
     const set=new Set(d.locked_fields)
     if(locked)set.add(fieldKey)
     else set.delete(fieldKey)
     return {...d,locked_fields:[...set]}
   })
 }
 function field(
   k:Exclude<keyof Settings,'groq'|'llm_web_search'|'discovery_mode'|'youtube_clean'|'spotify'|'lookup'|'shazam'|'shazam_seconds'|'shazam_windows'|'shazam_max_skew'|'auto_write'|'id3_v23'|'fetch_cover'|'fetch_lyrics'|'auto_rename'|'save_as_new'|'save_to_subfolder'|'subfolder_by'|'fill_missing_only'|'locked_fields'>,
   caption:string,
   placeholder:string,
   privateField=true
 ){
   return <label className="pref-field">
     <span>{caption}</span>
     <input autoComplete="off" type={privateField?'password':'text'} placeholder={placeholder} value={draft[k]} onChange={e=>setDraft(d=>({...d,[k]:e.target.value}))}/>
   </label>
 }
 function switchLine(label:string, checked:boolean, onChange:(v:boolean)=>void, disabled=false){
   return <label className={'pref-switch-line'+(disabled?' muted':'')}>
     <span className={'switch '+(checked?'on':'')}>
       <input type="checkbox" disabled={disabled} checked={checked} onChange={e=>onChange(e.target.checked)}/>
       <i/>
     </span>
     <span>{label}</span>
   </label>
 }
 function toggleRow(title:string, desc:string, checked:boolean, onChange:(v:boolean)=>void){
   return <label className="pref-toggle">
     <div className="pref-toggle-text">
       <b>{title}</b>
       <span>{desc}</span>
     </div>
     <span className={'switch '+(checked?'on':'')}>
       <input type="checkbox" checked={checked} onChange={e=>onChange(e.target.checked)}/>
       <i/>
     </span>
   </label>
 }
 function tabIcon(kind:PrefTabId){
   switch(kind){
     case 'save': return <FolderOutput/>
     case 'tags': return <Tag/>
     case 'media': return <FileText/>
     case 'audio': return <AudioLines/>
     case 'llm': return <Sparkles/>
   }
 }
 return <div className="shade" onMouseDown={e=>{if(e.target===e.currentTarget)close()}}><form className="modal modal-settings" role="dialog" aria-modal aria-label="设置" onSubmit={e=>{
    e.preventDefault()
    const clean:Settings={
      ...draft,
      acoustid:draft.acoustid.trim(),
      acoustid_user:draft.acoustid_user.trim(),
      shazam_proxy:draft.shazam_proxy.trim(),
      spotify_proxy:draft.spotify_proxy.trim(),
      spotify_cookie:draft.spotify_cookie.trim(),
      save_output_dir:draft.save_output_dir.trim(),
      rename_pattern:draft.rename_pattern.trim()||'{Artist} - {Title}',
      llm_base:draft.llm_base.trim(),
      model:draft.model.trim(),
      key:draft.key.trim(),
      brave:draft.brave.trim(),
      groq:false,
      groq_key:'',
    }
    if(clean.shazam){
      if(!Number.isInteger(clean.shazam_seconds)||clean.shazam_seconds<1||clean.shazam_seconds>60){setError('Shazam 窗口时长需为 1–60 的整数秒（推荐 12 秒）');setActiveTab('audio');return}
      if(!Number.isInteger(clean.shazam_windows)||clean.shazam_windows<1||clean.shazam_windows>5){setError('Shazam 多窗口数量需为 1–5 之间的整数');setActiveTab('audio');return}
      if(!Number.isFinite(clean.shazam_max_skew)||clean.shazam_max_skew<0||clean.shazam_max_skew>1){setError('Shazam 偏斜阈值需在 0–1 之间（0 表示关闭过滤）');setActiveTab('audio');return}
      if(clean.shazam_proxy){
        try{
          const u=new URL(clean.shazam_proxy)
          if(!['http:','https:','socks5:','socks5h:'].includes(u.protocol))throw Error()
        }catch{setError('Shazam 代理地址需为有效的 http / https / socks5 URL');setActiveTab('audio');return}
      }
    }
    const llmConfigured=!!(clean.llm_base||clean.model||clean.key||clean.brave||clean.llm_web_search)
    if(llmConfigured){
      try{
        const u=new URL(clean.llm_base)
        const host=u.hostname.toLowerCase()
        const isLocal=['localhost','127.0.0.1','[::1]'].includes(host)
        if(!clean.model||!(u.protocol==='https:'||(u.protocol==='http:'&&isLocal))||u.username||u.password||u.search||u.hash)throw Error()
        if(host==='api.groq.com'&&!clean.key&&!llmEnv[0]&&!llmEnv[1]){
          setError('使用 Groq 接口请填写 API Key 或设置系统环境变量 GROQ_API_KEY')
          setActiveTab('llm')
          return
        }
      }catch{
        setError('请填写有效的模型名和 HTTPS 基础地址（本机 Ollama/vLLM 允许 HTTP），或切回关闭模型')
        setActiveTab('llm')
        return
      }
    }
    save(clean)
 }}>
 <div className="modal-head">
   <div className="modal-head-brand">
     <Settings2/>
     <h2>设置</h2>
   </div>
   <button aria-label="关闭" type="button" className="icon" onClick={close}><X/></button>
 </div>

 <div className="pref-shell">
   <nav className="pref-sidebar" role="tablist" aria-label="设置分类标签页">
     {prefTabs.map(t=>(
       <button
         key={t.id}
         type="button"
         role="tab"
         aria-selected={activeTab===t.id}
         className={activeTab===t.id?'on':''}
         onClick={()=>{setError('');setActiveTab(t.id)}}
       >
         {tabIcon(t.id)}
         <span>{t.label}</span>
       </button>
     ))}
   </nav>

   <div className="pref-pane" role="tabpanel">
     {/* Tab 1: Custom Save */}
     {activeTab==='save'&&<>
       <section className="pref-group">
         <h3>自动重命名</h3>
         <p className="pref-desc">识别写入 ID3 后，按选定模板自动规范化 MP3 文件名（自动过滤非法字符并防重名覆盖）。</p>
         {switchLine('启用自动重命名', draft.auto_rename, v=>setDraft(d=>({...d,auto_rename:v})))}
         <div className="pref-field pref-compact">
           <select
             aria-label="自动重命名模板"
             disabled={!draft.auto_rename}
             value={draft.rename_pattern}
             onChange={e=>setDraft(d=>({...d,rename_pattern:e.target.value}))}
           >
             {RENAME_PATTERNS.map(p=><option key={p} value={p}>{p}</option>)}
           </select>
           <div className="pref-preview">示例预览：{previewRename(draft.rename_pattern)}</div>
         </div>
       </section>

       <div className="pref-sep"/>

       <section className="pref-group">
         <h3>保存模式</h3>
         <p className="pref-desc">默认情况下，自动匹配的 ID3 信息会直接覆盖写入原文件（同时自动备份支持回滚）。为避免改动原始文件，可启用「另存为新文件」。</p>
         {switchLine('另存为新文件（原文件保持不变）', draft.save_as_new, v=>setDraft(d=>({...d,save_as_new:v})))}
         <div className="pref-path-row">
           <input
             type="text"
             disabled={!draft.save_as_new}
             placeholder={defaultOutputDir||'D:/Downloads/ID3Genius（留空使用默认下载目录）'}
             value={draft.save_output_dir}
             onChange={e=>setDraft(d=>({...d,save_output_dir:e.target.value}))}
           />
           <button
             type="button"
             className="pref-dir-btn"
             disabled={!draft.save_as_new||!pickOutputDir}
             onClick={async()=>{
               if(!pickOutputDir)return
               const dir=await pickOutputDir()
               if(dir)setDraft(d=>({...d,save_output_dir:dir}))
             }}
           >
             更改目录
           </button>
         </div>

         {switchLine('按子文件夹分类归档', draft.save_to_subfolder, v=>setDraft(d=>({...d,save_to_subfolder:v})), !draft.save_as_new)}
         <div className="pref-field pref-compact">
           <select
             aria-label="子文件夹归档维度"
             disabled={!draft.save_as_new||!draft.save_to_subfolder}
             value={draft.subfolder_by}
             onChange={e=>setDraft(d=>({...d,subfolder_by:e.target.value as SubfolderMode}))}
           >
             {SUBFOLDER_MODES.map(m=><option key={m.value} value={m.value}>{m.label}</option>)}
           </select>
         </div>
       </section>
     </>}

     {/* Tab 2: Tags & Protection */}
     {activeTab==='tags'&&<>
       <section className="pref-group">
         <h3>自动写入与标准规范</h3>
         <p className="pref-desc">控制是否将最高权重识别结果自动原子写回音频文件，以及写入的 ID3v2 版本标准。</p>
         {switchLine('识别后自动写入 MP3 文件（关闭则为只读预览）', draft.auto_write, v=>setDraft(d=>({...d,auto_write:v})))}
         <label className="pref-field pref-compact">
           <span>写入 ID3 标准版本</span>
           <select value={draft.id3_v23?'2.3':'2.4'} onChange={e=>setDraft(d=>({...d,id3_v23:e.target.value==='2.3'}))}>
             <option value="2.3">ID3v2.3 (UTF-16 · 兼容 Windows / iTunes / 车机)</option>
             <option value="2.4">ID3v2.4 (UTF-8 · 现代媒体库规范)</option>
           </select>
         </label>
       </section>

       <div className="pref-sep"/>

       <section className="pref-group">
         <h3>原始数据保护</h3>
         <p className="pref-desc">启用后，文件中已有内容的 ID3 标签与原封面不会被覆盖，仅自动补全缺失的空白字段。</p>
         {switchLine('仅自动补全缺失字段（已有信息保持不变）', draft.fill_missing_only, v=>setDraft(d=>({...d,fill_missing_only:v})))}
       </section>

       <div className="pref-sep"/>

       <section className="pref-group">
         <div className="pref-group-head">
           <h3>ID3 字段锁定</h3>
           {draft.locked_fields.length>0&&(
             <button type="button" className="mini-btn" onClick={()=>setDraft(d=>({...d,locked_fields:[]}))}>
               清空锁定 ({draft.locked_fields.length})
             </button>
           )}
         </div>
         <p className="pref-desc">勾选需要锁定的特定字段（如歌曲名、艺人、专辑），自动匹配与写入时会跳过这些字段防止改动。</p>
         <div className="pref-lock-grid">
           {LOCKABLE_FIELDS.map(f=>{
             const checked=draft.locked_fields.includes(f.key)
             return <label key={f.key} className={'pref-check'+(checked?' on':'')}>
               <input type="checkbox" checked={checked} onChange={e=>toggleLockField(f.key,e.target.checked)}/>
               <span><b>{f.label}</b><small>{f.sub}</small></span>
             </label>
           })}
         </div>
       </section>
     </>}

     {/* Tab 3: Cover & Lyrics */}
     {activeTab==='media'&&<>
       <section className="pref-group">
         <h3>高清专辑封面 (APIC)</h3>
         <p className="pref-desc">按权重依次优选 Cover Art Archive Release、iTunes 600px、SpotAPI 640px、Deezer 与 Shazam 封面并内嵌至音频文件。</p>
         {toggleRow(
           '自动拉取并内嵌高清封面 (APIC)',
           draft.locked_fields.includes('cover')
             ? '注意：你已在「标签与保护」中锁定了封面字段，写入时将跳过封面更新'
             : '自动下载最佳清晰度官方封面，写前自动备份原有封面支持一键回滚',
           draft.fetch_cover,
           v=>setDraft(d=>({...d,fetch_cover:v}))
         )}
       </section>

       <div className="pref-sep"/>

       <section className="pref-group">
         <h3>内嵌歌词 (USLT)</h3>
         <p className="pref-desc">优先匹配 LRCLIB 同步时间戳 LRC，其次 SpotAPI 同步歌词与 Shazam 歌词，直接写入 USLT 帧供主流播放器显示。</p>
         {toggleRow(
           '自动拉取并内嵌歌词 (USLT)',
           '按时长严格核验匹配歌词，过滤时长不符的翻唱或误匹配文本',
           draft.fetch_lyrics,
           v=>setDraft(d=>({...d,fetch_lyrics:v}))
         )}
       </section>
     </>}

     {/* Tab 4: Discovery & Acoustic Fingerprints */}
     {activeTab==='audio'&&<>
       <section className="pref-group">
         <h3>地区偏好与并发调度</h3>
         <p className="pref-desc">控制官方繁简体译名偏好，以及双声纹与路径 C 公开搜索清洗的并发执行策略。</p>
         <div className="pref-grid-2">
           <label className="pref-field">
             <span>目标地区偏好</span>
             <select value={draft.country} onChange={e=>setDraft(d=>({...d,country:e.target.value}))}>
               {Object.entries({HK:'中国香港（繁体偏好）',TW:'中国台湾（繁体偏好）',CN:'中国大陆（简体偏好）',SG:'新加坡',US:'美国',JP:'日本',GB:'英国'}).map(([v,t])=><option key={v} value={v}>{t}</option>)}
             </select>
           </label>
           <label className="pref-field">
             <span>Stage 1 并发策略</span>
             <select value={draft.discovery_mode} onChange={e=>setDraft(d=>({...d,discovery_mode:e.target.value as Settings['discovery_mode']}))}>
               <option value="parallel_smart">三路并发 + 智能早停（推荐）</option>
               <option value="parallel_all">全量三路并发（最高准确度）</option>
               <option value="acoustic_first">声纹优先省流（冲突时再清洗）</option>
             </select>
           </label>
         </div>
         {toggleRow(
           '路径 C · YouTube Topic + 7 源免 Key 公开搜索清洗',
           '并发抓取 YouTube Topic、Bing、DuckDuckGo、Wikipedia 及酷狗/QQ/网易云/LRCLIB 公开页并交由 LLM 核验',
           draft.youtube_clean,
           v=>setDraft(d=>({...d,youtube_clean:v}))
         )}
       </section>

       <div className="pref-sep"/>

       <section className="pref-group">
         <h3>双声纹识别通道</h3>
         <div className={'pref-subcard '+(draft.shazam?'active':'')}>
           <label className="pref-subcard-head">
             <div>
               <h4>路径 A · Rust ShazamIO 声纹引擎</h4>
               <small>多窗口频谱声纹探测，支持静音跳过、偏斜过滤与串烧混音拦截（免 API Key）</small>
             </div>
             <span className={'switch '+(draft.shazam?'on':'')}>
               <input type="checkbox" aria-label="启用 Rust ShazamIO 声纹引擎" checked={draft.shazam} onChange={e=>setDraft(d=>({...d,shazam:e.target.checked}))}/>
               <i/>
             </span>
           </label>
           {draft.shazam&&<div className="pref-subcard-body">
             <div className="pref-grid-2">
               <label className="pref-field">
                 <span>窗口时长 (秒)</span>
                 <input type="number" min={1} max={60} step={1} value={draft.shazam_seconds} onChange={e=>setDraft(d=>({...d,shazam_seconds:Math.max(1,Math.min(60,Number(e.target.value)||12))}))}/>
               </label>
               <label className="pref-field">
                 <span>多窗口探测数 (1–5)</span>
                 <input type="number" min={1} max={5} step={1} value={draft.shazam_windows} onChange={e=>setDraft(d=>({...d,shazam_windows:Math.max(1,Math.min(5,Number(e.target.value)||3))}))}/>
               </label>
             </div>
             <div className="pref-grid-2">
               <label className="pref-field">
                 <span>最大偏斜阈值 (max_skew)</span>
                 <select value={String(draft.shazam_max_skew)} onChange={e=>setDraft(d=>({...d,shazam_max_skew:Number(e.target.value)}))}>
                   <option value="0.001">严格 (0.001)</option>
                   <option value="0.005">平衡推荐 (0.005)</option>
                   <option value="0.02">宽松 (0.02 · 允许轻微变速)</option>
                   <option value="0">关闭过滤 (0)</option>
                 </select>
               </label>
               {field('shazam_proxy','Shazam 代理 (可选)','http://127.0.0.1:7890',false)}
             </div>
           </div>}
         </div>

         <div className={'pref-subcard '+(draft.lookup?'active':'')}>
           <label className="pref-subcard-head">
             <div>
               <h4>路径 B · AcoustID / Chromaprint 声纹联网 <span className="pref-badge good">内置 {ACOUSTID_KEY_POOL.length} 密钥池</span></h4>
               <small>每次识别随机取 Key，遇限流或访问失败自动随机切换重试</small>
             </div>
             <span className={'switch '+(draft.lookup?'on':'')}>
               <input type="checkbox" aria-label="启用 AcoustID 声纹联网" checked={draft.lookup} onChange={e=>setDraft(d=>({...d,lookup:e.target.checked}))}/>
               <i/>
             </span>
           </label>
           {draft.lookup&&<div className="pref-subcard-body">
             <div className="pref-field">
               <span>AcoustID 应用密钥（当前选用 · 支持手填或随机切换）</span>
               <div className="pref-key-row">
                 <input
                   autoComplete="off"
                   type="text"
                   placeholder={caps[0]?'已检测到 ACOUSTID_APP_KEY':`已内置 ${ACOUSTID_KEY_POOL.length} 个应用密钥，点击右侧随机切换`}
                   value={draft.acoustid}
                   onChange={e=>setDraft(d=>({...d,acoustid:e.target.value}))}
                 />
                 <button
                   type="button"
                   className="pref-rand-btn"
                   onClick={()=>setDraft(d=>({...d,acoustid:pickRandomAcoustidKey(d.acoustid.trim())}))}
                   title={`从内置 ${ACOUSTID_KEY_POOL.length} 个 AcoustID 密钥中随机切换一个`}
                 >
                   <Shuffle/>随机切换 Key
                 </button>
               </div>
               <small className="pref-pool-note">
                 {ACOUSTID_KEY_POOL.includes(draft.acoustid.trim())
                   ? `当前密钥来自内置 ${ACOUSTID_KEY_POOL.length} 密钥池（第 #${ACOUSTID_KEY_POOL.indexOf(draft.acoustid.trim())+1} 号）；识别时自动随机分配并失败切换`
                   : '当前为自定义密钥；访问失败时仍自动回退内置 300 密钥池随机重试'}
               </small>
             </div>
             {field('acoustid_user','AcoustID 用户密钥 (可选)',caps[1]?'已检测到 ACOUSTID_USER_KEY':'已默认集成用户密钥（可选）')}
           </div>}
         </div>
       </section>
     </>}

     {/* Tab 5: Unified LLM Layer */}
     {activeTab==='llm'&&<>
       <section className="pref-group">
         <h3>统一 LLM 模型层与智能裁决</h3>
         <p className="pref-desc">统一 OpenAI 兼容协议，支持默认 AntDigital MaaS、Groq、OpenAI、DeepSeek 及本机 Ollama/vLLM 任意端点。</p>
         <label className="pref-field">
           <span>服务预设（选定后仍可自由修改下方地址与模型名）</span>
           <select value={preset} onChange={e=>applyPreset(e.target.value as LlmPreset)}>
             <option value="antdigital">默认 · AntDigital MaaS（deepseek-v4.1-flash-1214）</option>
             <option value="groq">Groq · OpenAI 兼容（默认 openai/gpt-oss-120b + 联网）</option>
             <option value="openai">OpenAI · gpt-4o-mini</option>
             <option value="deepseek">DeepSeek · deepseek-chat</option>
             <option value="ollama">本机 Ollama · qwen2.5:7b</option>
             <option value="custom">自定义 OpenAI 兼容模型端点</option>
             <option value="off">关闭模型（仅音乐目录 + 确定性规则裁决）</option>
           </select>
         </label>

         {preset!=='off'&&<div className="pref-inset">
           {field('llm_base','API 基础地址 (OpenAI 兼容)','https://maas-api.antdigital.com/v1 或 http://127.0.0.1:11434/v1',false)}
           <div className="pref-grid-2">
             {field('model','模型名 (自定义模型 ID)','如 deepseek-v4.1-flash-1214、gpt-4o-mini',false)}
             {field('key','API 密钥 (Bearer Token)',envKeyPlaceholder())}
           </div>
           <div className="pref-divider"/>
           {toggleRow(
             '启用原生联网搜索工具 (browser_search)',
             '仅适用于 Groq openai/gpt-oss-* 等服务端原生联网模型；默认 AntDigital 请保持关闭',
             draft.llm_web_search,
             v=>setDraft(d=>({...d,llm_web_search:v}))
           )}
           {field('brave','Brave Search 密钥 (可选附加 · 留空自动使用 7 源免 Key 公开搜索)','留空即免 Key 并发检索 Bing/DuckDuckGo/Wiki/酷狗/QQ/网易云/LRCLIB')}
         </div>}
       </section>
     </>}
   </div>
 </div>

 <footer>
   {error?<span className="pref-error" role="alert"><TriangleAlert/>{error}</span>:<span className="pref-foot-hint">保存后将在下次识别任务立即生效 · 敏感密钥不写入本地缓存</span>}
   <div className="pref-foot-actions">
     <button type="button" onClick={close}>取消</button>
     <button className="primary">保存设置</button>
   </div>
 </footer>
 </form></div>
}
