import acoustidKeysJson from './acoustidKeys.json'

export const coreFields = {
  title:'歌曲名', subtitle:'副标题 / 版本', artist:'艺人', album:'专辑', album_artist:'专辑艺人',
  track:'曲号', disc:'碟号'
} as const

export const releaseFields = {
  date:'发行日期', original_date:'原始发行日期', genre:'流派', isrc:'ISRC 录音码',
  publisher:'唱片公司 / 厂牌', copyright:'版权信息', release_country:'发行国家/地区',
  release_type:'发行类型', media_format:'媒介格式', barcode:'条形码', catalog_number:'目录编号',
  compilation:'合辑标记'
} as const

export const creditFields = {
  composer:'作曲', lyricist:'作词', conductor:'指挥', remixer:'混音',
  bpm:'速度 (BPM)', initial_key:'调性', language:'语言', encoded_by:'编码信息', comment:'备注'
} as const

export const idFields = {
  mb_recording_id:'MB Recording ID', mb_release_id:'MB Album ID',
  mb_release_group_id:'MB Release Group ID', mb_artist_id:'MB Artist ID',
  acoustid_id:'AcoustID', shazam_key:'Shazam Track Key'
} as const

export const fields = {
  ...coreFields,
  ...releaseFields,
  ...creditFields,
  ...idFields,
  lyrics:'内嵌歌词'
} as const

export const frameCodeMap:Record<keyof typeof fields,string> = {
  title:'TIT2', subtitle:'TIT3', artist:'TPE1', album:'TALB', album_artist:'TPE2',
  track:'TRCK', disc:'TPOS', date:'TDRC', original_date:'TDOR', genre:'TCON',
  isrc:'TSRC', publisher:'TPUB', copyright:'TCOP', release_country:'TXXX',
  release_type:'TXXX', media_format:'TMED', barcode:'TXXX', catalog_number:'TXXX',
  compilation:'TCMP', composer:'TCOM', lyricist:'TEXT', conductor:'TPE3',
  remixer:'TPE4', bpm:'TBPM', initial_key:'TKEY', language:'TLAN',
  encoded_by:'TENC', comment:'COMM', mb_recording_id:'UFID', mb_release_id:'TXXX',
  mb_release_group_id:'TXXX', mb_artist_id:'TXXX', acoustid_id:'TXXX',
  shazam_key:'TXXX', lyrics:'USLT'
}

export type Tags = Record<keyof typeof fields,string>

export type CoverArt = {
  present:boolean; mime:string; bytes:number; width:number; height:number;
  pic_type:string; description:string; data_url:string
}

export type RawId3Frame = {
  id:string; label:string; subkey:string; value:string
}

export type WriteReceipt = {
  status:string; written:boolean; id3_version:string; frames_written:number;
  fields_updated:number; cover_written:boolean; lyrics_written:boolean;
  bytes_before:number; bytes_after:number; backup_saved:boolean;
  output_path?:string; renamed_to?:string; error:string
}

export type FieldCandidate = {
  value:string; source:string; tier:string; weight:number; note:string
}

export type FieldDecision = {
  field:string; label:string; frame_id:string; value:string; previous_value:string;
  source:string; tier:string; weight:number; action:string; candidates:FieldCandidate[]
}

export type SpotifyTrace = {
  status:string; strategy:string; track_id:string; query:string; operations?:string[]; message:string
}

export type YouTubeCandidate = {
  video_id:string; url:string; title:string; channel:string; duration_ms:number;
  is_topic:boolean; label:string; composer:string; lyricist:string; remixer:string;
  album:string; released:string
}

export type PublicSearchHit = {
  source:string; kind:string; title:string; artist:string; album:string;
  snippet:string; url:string; duration_ms:number
}

export type SemanticTrace = {
  status:string; query:string; youtube_used:boolean; youtube_hits:YouTubeCandidate[];
  web_hits?:PublicSearchHit[];
  llm_used:boolean; llm_model:string; llm_request_id:string;
  cleaned_title:string; cleaned_artist:string; cleaned_version:string; cleaned_remixer:string;
  topic_label:string; topic_composer:string; topic_lyricist:string; topic_album:string;
  reason:string
}

export type IdentityAnchor = {
  title:string; artist:string; version:string; remixer:string;
  isrc:string; mb_recording_id:string; spotify_track_id:string;
  source_path:string; confidence:number
}

export type GoldenAnchor = {
  primary:IdentityAnchor;
  runner_up?:IdentityAnchor;
  decision_basis:string;
  merged_cross_language:boolean;
  needs_catalog_hydration:boolean;
  platform_fallback_used:boolean
}

export type PivotTrace = {
  isrc_queried:string; mb_recording_id:string; mb_release_id:string; mb_release_group_id:string;
  mb_artist_id:string; localized_artist:string; deezer_track_id:string; deezer_title:string;
  deezer_album:string; deezer_cover_url:string; spotify?:SpotifyTrace; e1_locked:boolean;
  cover_source:string; cover_url:string; cover_bytes:number; lyrics_source:string;
  lyrics_synced:boolean; lyrics_lines:number; cluster_album:string; cluster_siblings:number;
  distance_score:number; margin_score:number
}

export type Song = {
  id:string; stamp:string; path:string; name:string; tags:Tags;
  duration:number; version:string; bitrate:number; rate:number;
  channels:number; file_size:number; has_id3v1:boolean; has_ape:boolean;
  frame_count:number; cover:CoverArt; raw_frames:RawId3Frame[];
  issue:string; error:string
}

export type Evidence = {
  tags:Tags; url:string; rank:number; source:string; ms:number;
  reason:string; recording:string; album_id:string; artwork_url?:string
}

type Research = {
  model:string; request_id:string; queries:string[];
  pages:{title:string;url:string}[];
  video_checks:{title:string;url:string;channel:string;seconds:number}[];
  source_checks:{source:string;url:string;title:string;creator:string;duration_ms:number;kind:string;matched:boolean;reason:string}[];
  proposal?:{title:string;artist:string}; attempts:number
}

type Fingerprint = {
  status:string; sha256:string; seconds:number; matches:number;
  recordings:number; top_score?:number; ids:string[]; message:string
}

export type ShazamProvider = {caption:string; provider_type:string; uri:string}
export type ShazamWindow = {
  window_index:number; offset_ms:number; signature_ms:number; rms:number;
  status:string; track_key:string; title:string; artist:string;
  match_count:number; time_skew:number; frequency_skew:number;
  retry_ms?:number|null; rejected_reason:string; error:string
}
export type Shazam = {
  status:string; track_key:string; title:string; artist:string; album:string;
  label:string; released:string; genre:string; isrc:string; artist_id:string;
  apple_track_id:string; signature_ms:number; best_offset_ms:number;
  windows_probed:number; consensus_votes:number; distinct_tracks:number;
  match_count:number; time_skew:number; frequency_skew:number; url:string;
  apple_music_url:string; spotify_uri:string; youtube_link:string;
  youtube_title:string; youtube_video_url:string; photo_url:string;
  has_lyrics:boolean; lyrics_lines:number; lyrics_provider:string;
  lyrics_text?:string; providers:ShazamProvider[]; warnings:string[];
  windows:ShazamWindow[]; skip_reason:string; error_kind:string; error:string
}

export type RecognitionScheme = {
  path_id:string; label:string; status:string; confidence:number;
  evidence_tier:number; tags:Tags; reason:string; evidence_count:number;
  top_url:string; notes:string[]
}
export type Adjudication = {
  winner:string; agreement:string; strategy:string; llm_used:boolean;
  llm_request_id:string; summary:string; schemes:RecognitionScheme[]
}

export type ResultData = {
  status:'matched'|'partial'|'unresolved'|'failed';
  reason:string;
  tags:Tags;
  evidence:Evidence[];
  notes:string[];
  research?:Research;
  semantic?:SemanticTrace;
  golden_anchor?:GoldenAnchor;
  fingerprint?:Fingerprint;
  shazam?:Shazam;
  adjudication?:Adjudication;
  pivot?:PivotTrace;
  field_decisions?:FieldDecision[];
  write_receipt?:WriteReceipt;
  before_tags?:Tags;
  cover_data_url?:string;
}

export const statuses = {
  idle:'未查询', queued:'等待中', running:'识别写入中',
  matched:'已匹配', partial:'部分匹配', unresolved:'未确定', failed:'失败'
}
export type Phase = keyof typeof statuses
export type Update = {id:string; phase:'running'|'done'; result:ResultData|null; song?:Song|null}

export type CoverPick = {
  path:string; data_url:string; mime:string; bytes:number
}

export type ManualEditItem = {
  id:string; song:Song|null; receipt:WriteReceipt
}

export type ManualEditReport = {
  updated:number; failed:number; items:ManualEditItem[]
}

export type SingleDraft = {
  songId:string;
  patch:Partial<Record<keyof Tags,string>>;
  coverMode:'keep'|'replace'|'remove';
  coverPreview?:string;
  coverPath?:string;
  coverMeta?:string;
}

export const BATCH_EDIT_FIELDS: {key:Exclude<keyof Tags,'title'|'lyrics'>; label:string; placeholder:string}[] = [
  {key:'artist', label:'艺人', placeholder:'如 陳奕迅'},
  {key:'album', label:'专辑', placeholder:'如 認了吧'},
  {key:'album_artist', label:'专辑艺人', placeholder:'如 陳奕迅 / Various Artists'},
  {key:'genre', label:'流派', placeholder:'如 國語流行樂 / Cantopop'},
  {key:'date', label:'发行日期 / 年份', placeholder:'YYYY 或 YYYY-MM-DD'},
  {key:'disc', label:'碟号', placeholder:'如 1/1'},
  {key:'publisher', label:'唱片公司 / 厂牌', placeholder:'如 Cinepoly / Universal'},
  {key:'composer', label:'作曲', placeholder:'如 Christopher Chak'},
  {key:'lyricist', label:'作词', placeholder:'如 林夕'},
  {key:'remixer', label:'混音', placeholder:'如 Tiësto'},
  {key:'comment', label:'备注', placeholder:'可选备注信息'},
]

export const DEFAULT_LLM_BASE = 'https://maas-api.antdigital.com/v1'
export const DEFAULT_LLM_MODEL = 'deepseek-v4.1-flash-1214'
export const DEFAULT_LLM_KEY = 'sk-EfEiM1aw5566qHv7Ib8TIDDgu9B2KVz3FHGTRGYNwBcmyIFr'
export const ACOUSTID_KEY_POOL: readonly string[] = acoustidKeysJson
export const DEFAULT_ACOUSTID_USER_KEY = 'l2enBZ871y'
export const GROQ_DEFAULT_BASE = 'https://api.groq.com/openai/v1'
export const GROQ_DEFAULT_MODEL = 'openai/gpt-oss-120b'

export function pickRandomAcoustidKey(exclude?: string): string {
  const pool = ACOUSTID_KEY_POOL
  if (!pool.length) return ''
  if (pool.length === 1) return pool[0]
  const candidates = exclude ? pool.filter(k => k !== exclude) : pool
  const arr = candidates.length ? candidates : pool
  const buf = new Uint32Array(1)
  crypto.getRandomValues(buf)
  return arr[buf[0] % arr.length]
}

export type DiscoveryMode = 'parallel_smart'|'parallel_all'|'acoustic_first'
export type SubfolderMode = 'artist'|'album'|'artist_album'|'genre'|'year'

export const RENAME_PATTERNS = [
  '{Artist} - {Title}',
  '{Title} - {Artist}',
  '{Track} - {Artist} - {Title}',
  '{Track} - {Title}',
  '{Album} - {Track} - {Title}',
  '{Artist} - {Album} - {Title}',
  '{Title}',
] as const

export const SUBFOLDER_MODES: {value:SubfolderMode; label:string}[] = [
  {value:'artist', label:'按艺人（Artist）'},
  {value:'album', label:'按专辑（Album）'},
  {value:'artist_album', label:'按 艺人 / 专辑（Artist / Album）'},
  {value:'genre', label:'按流派（Genre）'},
  {value:'year', label:'按发行年份（Year）'},
]

export const LOCKABLE_FIELDS: {key:string; label:string; sub:string}[] = [
  {key:'title', label:'歌曲名', sub:'Title'},
  {key:'artist', label:'艺人', sub:'Artist'},
  {key:'album_artist', label:'专辑艺人', sub:'Album Artist'},
  {key:'album', label:'专辑', sub:'Album'},
  {key:'genre', label:'流派', sub:'Genre'},
  {key:'date', label:'年份 / 日期', sub:'Year'},
  {key:'track', label:'曲号', sub:'Track Number'},
  {key:'bpm', label:'速度', sub:'BPM'},
  {key:'initial_key', label:'调性', sub:'Key'},
  {key:'cover', label:'封面', sub:'Cover'},
]

export function previewRename(pattern:string):string{
  const p=(pattern||'{Artist} - {Title}')
    .replaceAll('{Artist}','Ed Sheeran')
    .replaceAll('{Title}','Shape of You')
    .replaceAll('{Album}','Divide')
    .replaceAll('{Track}','04')
    .replaceAll('{Year}','2017')
    .replaceAll('{Genre}','Pop')
  return p + '.mp3'
}

export type Settings = {
  country:string; model:string; llm_base:string; key:string;
  llm_web_search:boolean;
  discovery_mode:DiscoveryMode;
  youtube_clean:boolean;
  spotify:boolean; spotify_proxy:string; spotify_cookie:string;
  spotify_client_id:string; spotify_client_secret:string;
  acoustid:string; acoustid_user:string; brave:string;
  groq:boolean; groq_key:string; lookup:boolean;
  shazam:boolean; shazam_seconds:number; shazam_windows:number;
  shazam_max_skew:number; shazam_proxy:string;
  auto_write:boolean; id3_v23:boolean; fetch_cover:boolean; fetch_lyrics:boolean;
  auto_rename:boolean; rename_pattern:string;
  save_as_new:boolean; save_output_dir:string;
  save_to_subfolder:boolean; subfolder_by:SubfolderMode;
  fill_missing_only:boolean; locked_fields:string[];
}

export const duration = (ms:number)=>{
  const t=Math.round(ms/1000)
  return ms? Math.floor(t/60)+':'+String(t%60).padStart(2,'0') : '—'
}

export const formatBytes = (bytes:number)=>{
  if(!bytes) return '0 B'
  if(bytes<1024) return bytes+' B'
  if(bytes<1048576) return (bytes/1024).toFixed(1)+' KB'
  return (bytes/1048576).toFixed(2)+' MB'
}

function num(key:string,fallback:number,min:number,max:number):number{
  const raw=localStorage.getItem(key)
  if(raw===null)return fallback
  const n=Number(raw)
  return Number.isFinite(n)&&n>=min&&n<=max?n:fallback
}

export function config():Settings{
  const explicitOff=localStorage.getItem('llmExplicitOff')==='true'
  const legacyGroq=localStorage.getItem('groq')==='true'
  const savedBase=(localStorage.getItem('modelBase')||'').trim()
  const savedModel=(localStorage.getItem('model')||'').trim()
  const savedWebSearch=localStorage.getItem('llmWebSearch')
  const migratedGroq=!explicitOff&&legacyGroq&&!savedBase
  const useDefaultLlm=!explicitOff&&!savedBase&&!migratedGroq
  const llm_base=explicitOff?'':(savedBase||(migratedGroq?GROQ_DEFAULT_BASE:DEFAULT_LLM_BASE))
  const model=explicitOff?'':(savedModel||(migratedGroq?GROQ_DEFAULT_MODEL:(useDefaultLlm?DEFAULT_LLM_MODEL:'')))
  const normBase=llm_base.replace(/\/+$/,'').toLowerCase()
  const key=normBase===DEFAULT_LLM_BASE?DEFAULT_LLM_KEY:''
  const savedMode=localStorage.getItem('discoveryMode')
  const discovery_mode:DiscoveryMode=(savedMode==='parallel_all'||savedMode==='acoustic_first')?savedMode:'parallel_smart'
  const savedSub=localStorage.getItem('subfolderBy')
  const subfolder_by:SubfolderMode=(savedSub==='album'||savedSub==='artist_album'||savedSub==='genre'||savedSub==='year')?savedSub:'artist'
  let locked_fields:string[]=[]
  try{
    const parsed=JSON.parse(localStorage.getItem('lockedFields')||'[]')
    if(Array.isArray(parsed))locked_fields=parsed.filter((x):x is string=>typeof x==='string')
  }catch{locked_fields=[]}
  return {
    country:localStorage.getItem('region')||'HK',
    model,
    llm_base,
    key,
    llm_web_search:explicitOff?false:(savedWebSearch!==null?savedWebSearch==='true':migratedGroq),
    discovery_mode,
    youtube_clean:localStorage.getItem('youtubeClean')!=='false',
    spotify:localStorage.getItem('spotifyEnabled')!=='false',
    spotify_proxy:'',
    spotify_cookie:'',
    spotify_client_id:'',
    spotify_client_secret:'',
    acoustid:pickRandomAcoustidKey(),
    acoustid_user:DEFAULT_ACOUSTID_USER_KEY,
    brave:'',
    groq:false,
    groq_key:'',
    lookup:localStorage.getItem('lookup')!=='false',
    shazam:localStorage.getItem('shazam')!=='false',
    shazam_seconds:Math.round(num('shazam_seconds',12,1,60)),
    shazam_windows:Math.round(num('shazam_windows',3,1,5)),
    shazam_max_skew:num('shazam_max_skew',0.005,0,1),
    shazam_proxy:'',
    auto_write:localStorage.getItem('auto_write')!=='false',
    id3_v23:localStorage.getItem('id3_v23')!=='false',
    fetch_cover:localStorage.getItem('fetch_cover')!=='false',
    fetch_lyrics:localStorage.getItem('fetch_lyrics')!=='false',
    auto_rename:localStorage.getItem('autoRename')==='true',
    rename_pattern:localStorage.getItem('renamePattern')||'{Artist} - {Title}',
    save_as_new:localStorage.getItem('saveAsNew')==='true',
    save_output_dir:localStorage.getItem('saveOutputDir')||'',
    save_to_subfolder:localStorage.getItem('saveToSubfolder')==='true',
    subfolder_by,
    fill_missing_only:localStorage.getItem('fillMissingOnly')==='true',
    locked_fields,
  }
}
