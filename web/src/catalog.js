// Release metadata for the three official players. Audio stays with YouTube.
export const layouts=[
  ['side','Side by side','side'],['center','Center','center'],['cover','Full cover','cover'],['lyrics','Lyrics only','lyrics'],
  ['card','Card','card'],['vinyl','Vinyl','vinyl'],['panorama','Panorama','panorama'],['cinema','Cinema','cinema']
];
export const appViews=[
  ['home','Home','Play your local files and find new music on YouTube Music in the same window.'],
  ['fullscreen-side','Lyrics','See words light up in time, with an optional Latin reading under the original.'],
  ['fullscreen-cover','Full cover','Let the artwork take the whole window and switch layouts as you listen.'],
  ['stats-top','Stats','Explore top tracks, favorite artists and the hours you listen most.'],
  ['settings','Settings','Choose your accent, desktop backdrop and language.']
];
export const wrapList=[
  ['Cassette','An ivory tape sleeve with top songs and artists'],['Magazine','A dark music magazine with a full-bleed cover photo'],
  ['Numbers','Minutes, songs and hours in blocks of color'],['Signature','A quiet blue and black listening summary'],['Receipt','A printed receipt listing favorite tracks'],
  ['Neon','Pink neon lettering on midnight blue'],['Minimal','A typographic listening summary on ivory'],['Aurora','A blue and green listening report'],
  ['Poster','Black type printed on a vermilion poster'],['Polaroid','A collage of album covers on photographic paper']
];
export const asset=path=>globalThis.__nabyLocal?.[path]||'assets/'+path;
export const records=[
  {id:'suzume',name:'Suzume',jp:'すずめ',artist:'RADWIMPS feat. Toaka',small:'RADWIMPS',bg:'#123956',accent:'#81dbff',
    video:'9LW9DpmhrPE',duration:236.401,lyricId:31745703,offset:0,start:36.95,
    album:'https://music.apple.com/us/album/1647111945',label:'℗ 2022 voque ting co.,ltd.',release:'Suzume (feat. Toaka) · Single',kind:'Official audio',source:'RADWIMPS'},
  {id:'haru',name:'Haru wo Tsugeru',jp:'春を告げる',artist:'yama',small:'yama',bg:'#34214e',accent:'#edb2ee',
    video:'EwpKUV0ECvQ',duration:196.521,lyricId:1877806,offset:0,start:0,
    album:'https://music.apple.com/us/album/1506186425',label:'℗ 2020 yama',release:'Haru Wo Tsugeru · Single',kind:'Official audio',source:'yama'},
  {id:'kaiju',name:'Kaiju',jp:'怪獣',artist:'sakanaction',small:'sakanaction',bg:'#25343d',accent:'#b7eee3',
    video:'a8dgNdJVluc',duration:289.321,lyricId:39331739,offset:7.64,start:7.6,
    album:'https://music.apple.com/us/album/kaiju/1795905599?i=1795905600',label:'℗ 2025 Victor Entertainment',release:'Kaiju · Single',kind:'Music video',source:'sakanaction'}
].map(r=>({...r,art:asset('records/'+r.id+'.webp'),link:'https://www.youtube.com/watch?v='+r.video,lines:[[r.jp,r.name]],times:[0],ends:[r.duration]}));
export const clock=t=>Math.floor((t||0)/60)+':'+String(Math.floor((t||0)%60)).padStart(2,'0');
export const clamp=(v,a=0,b=1)=>Math.max(a,Math.min(v,b));
