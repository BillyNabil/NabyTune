import {icons} from './icons.js';
import {asset} from './catalog.js';
const $=(s,parent=document)=>parent.querySelector(s);
export const eqNames=['Flat','Bass','Vocal','Treble','Loud','Soft'];
const presets=[[0,0,0,0,0],[6,3,0,-1,0],[-2,-1,3,4,1],[-1,0,0,3,6],[5,2,0,2,4],[1,0,-1,-2,-4]];

export function equalizer({notify,pauseStream,frames,state}){
  const audio=$('#audio'),check=$('#check'),file=$('#audio-file');
  let ac,source,compressor,analyser,spectrum,bands=[],trims=[],preamp;
  let db=[0,0,0,0,0],presetIdx=0,selectPreset=()=>{},localURL='';
  const loop=asset('audio/check.mp3');
  audio.volume=.36;
  const meter=$('.eq-meter'),stems=Array.from({length:17},()=>{
    const bar=document.createElement('i');meter.append(bar);return bar;
  });
  let lastMeter=0;
  frames.add(now=>{
    if(!analyser||audio.paused||state.reduce||!state.inStudio||document.hidden||now-lastMeter<.032)return;
    lastMeter=now;
    analyser.getByteFrequencyData(spectrum);
    stems.forEach((el,i)=>{
      const start=Math.floor(1.411**i),end=Math.min(Math.ceil(1.411**(i+1)),spectrum.length);
      let peak=0;
      for(let j=start;j<end;j++)peak=Math.max(peak,spectrum[j]);
      el.style.transform='scaleY('+(0.08+.92*(peak/255)**2).toFixed(3)+')';
    });
  });
  const freqs=[60,230,910,3600,14000];
  function initAudio(){
    try{
      if(!ac){
        const Ctx=window.AudioContext||window.webkitAudioContext;
        if(!Ctx)return;
        ac=new Ctx();
        source=ac.createMediaElementSource(audio);
        preamp=ac.createGain();source.connect(preamp);
        let last=preamp;
        bands=freqs.map((f,i)=>{
          const band=ac.createBiquadFilter();
          band.type=!i?'lowshelf':i===4?'highshelf':'peaking';
          band.frequency.value=f;band.Q.value=.89;band.gain.value=db[i];
          last.connect(band);last=band;return band;
        });
        compressor=ac.createDynamicsCompressor();
        compressor.threshold.value=-4;compressor.knee.value=7;
        compressor.ratio.value=4;compressor.attack.value=.012;compressor.release.value=.18;
        analyser=ac.createAnalyser();analyser.fftSize=512;analyser.smoothingTimeConstant=.81;
        spectrum=new Uint8Array(analyser.frequencyBinCount);
        last.connect(compressor);compressor.connect(analyser);analyser.connect(ac.destination);
        updateFilters();
      }
      if(ac.state!=='running')ac.resume().catch(()=>{});
    }catch{
      if(source&&ac)try{source.disconnect();source.connect(ac.destination)}catch{}
    }
  }
  function updateFilters(){
    if(!ac||!preamp)return;
    const at=ac.currentTime;
    bands.forEach((band,i)=>band.gain.setTargetAtTime(db[i],at,.025));
    preamp.gain.setTargetAtTime(Math.pow(10,-Math.max(0,...db)*.45/20),at,.044);
  }
  function syncBands(){
    trims.forEach(({slider,out},i)=>{
      const val=db[i];
      slider.value=val;slider.style.setProperty('--progress',((val+12)*100/24)+'%');
      out.value=(val>0?'+':'')+val+' dB';
      slider.setAttribute('aria-valuetext',out.value);
    });
    updateFilters();selectPreset(presetIdx);
  }
  function preset(i){
    presetIdx=i;db=[...presets[i]];syncBands();
  }
  for (let [i,name] of ['60 Hz','230 Hz','910 Hz','3.6 kHz','14 kHz'].entries()){
    const col=document.createElement('div');col.className='band';
    col.innerHTML='<output for="band-'+i+'"></output><div class="slider"><input type="range" min="-12" max="12" step="1" value="0" id="band-'+i+'" aria-orientation="vertical"></div><label for="band-'+i+'">'+name+'</label>';
    $('#bands').append(col);
    const slider=$('input',col),out=$('output',col);
    trims.push({slider,out});
    slider.addEventListener('input',()=>{db[i]=Number(slider.value);presetIdx=presets.findIndex(p=>p.every((v,j)=>v===db[j]));syncBands()});
    slider.addEventListener('dblclick',()=>{db[i]=0;presetIdx=-1;syncBands()});
  }
  $('#reset-eq').onclick=()=>preset(0);syncBands();

  function setButton(on){
    meter.hidden=!on||state.reduce;
    check.innerHTML=on?icons.pause:icons.play;
    check.setAttribute('aria-label',on?'Pause EQ sample':'Play EQ sample');
    $('#local-label').textContent=localURL?(on?'Playing on this device':'File on this device'):(on?'Playing test loop':'18 s test loop');
  }
  async function play(){
    pauseStream();initAudio();
    if(!bands.length){notify('This browser can play the sample without EQ. Try a browser with Web Audio support.')}
    if(!audio.getAttribute('src'))audio.src=localURL||loop;
    try{await audio.play()}catch(e){if(e.name!=='AbortError')notify('Choose a supported audio file or try the sample loop.')}
  }
  function stop(){audio.pause();setButton(false)}
  check.onclick=()=>{if(audio.paused)play();else stop()};
  audio.onplay=()=>setButton(true);audio.onpause=()=>setButton(false);
  $('#local-track').onclick=()=>{
    if(localURL){
      stop();URL.revokeObjectURL(localURL);localURL='';
      audio.src=loop;audio.loop=true;
      $('#local-name').textContent='Sound check';
      $('#local-track').innerHTML=icons.folder+'Open file';
      file.value='';setButton(false);return;
    }
    file.click();
  };
  file.onchange=()=>{
    const audioFile=file.files?.[0];if(!audioFile)return;
    if(!audioFile.type.startsWith('audio/')&&!/\.(mp3|m4a|flac|ogg|wav|aac|opus)$/i.test(audioFile.name)){notify('Choose an audio file.');return}
    stop();if(localURL)URL.revokeObjectURL(localURL);
    localURL=URL.createObjectURL(audioFile);
    $('#local-name').textContent=audioFile.name;
    $('#local-track').innerHTML=icons.close+'Close file';
    audio.loop=false;audio.src=localURL;play();
  };
  return {stop,play,active:()=>!audio.paused,preset,getPreset:()=>presetIdx,onPreset(fn){selectPreset=fn}};
}
