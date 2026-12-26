<script>
  import SettingRange from "#components/SettingRange.svelte";
  import SettingSelect from "#components/SettingSelect.svelte";
  import {onMount} from "svelte";
  import {api,toast} from "#helpers/core.js";
  let {settings,save,pending}=$props();
  let proposal=$state(null), busy=$state(""), group=$state(null), delay=$state(0);
  const controller=new AbortController();
  const url="/api/speaker/group";
  let queryId=0;
  let manual=$state(false);
  async function load(){
    if (busy) return;
    const seq=++queryId;
    try{const data=await api("GET",url,undefined,{signal:controller.signal});
      if(seq===queryId){if(!group)delay=data.delay||0;group=data}
    }catch{/* Сдвиг звука покажем, когда колонка ответит. */}
  }
  onMount(()=>{void load();const id=setInterval(()=>{if(!document.hidden)void load()},5000);return ()=>{controller.abort();clearInterval(id)}});
  async function action(mode, delayArg){
    if(busy)return;
    const signal=controller.signal;
    queryId++;busy=mode;
    try{
      if(mode==="measure"){
        manual=false;
        proposal=(await api("POST","/api/speaker/room",{},{signal})).eq;
      }else if(mode==="sync_volume"){
        const data=await api("POST",url,{mode:"sync_volume",sync_volume:Boolean(delayArg)},{signal});
        group=data;
      }else{
        const data=await api("POST",url,{mode,side:group?.side||"both",delay},{signal});
        group=data;delay=data.delay||0;
      }
    }catch(e){if(!signal.aborted)toast(e.message,true)}
    finally{busy=""}
  }
  function apply(eq){void save("room_eq",()=>({room_eq:eq}),"Акустика обновлена");proposal=null}
  let cuts=$derived(settings.room_eq||[0,0,0,0,0]);
  let changed=$derived(!!proposal && proposal.some((value,i)=>value!==cuts[i]));
</script>

<section class="sec">
  <div class="sec-h"><h2>Акустика комнаты</h2></div>
  <div class="sec-b">
    <div class="f">
      <label for="room-measure">Коррекция</label>
      <span class="ctl">
        {#if cuts.some(Boolean)}<button class="btn ghost" disabled={pending.has("room_eq")} onclick={()=>apply([0,0,0,0,0])}>Отключить</button>{/if}
        <button id="room-measure" class="btn primary" disabled={!!busy} onclick={()=>action("measure")}>{busy==="measure"?"Измеряю…":"Измерить"}</button>
      </span>
      <small>
        {#if proposal && !manual}{!changed?(cuts.some(Boolean)?"Замер совпал с текущей поправкой, менять нечего.":"Заметных пиков нет, коррекция не нужна."):proposal.some(Boolean)?"Можно приглушить выделяющиеся частоты — проверьте поправку ниже.":"Заметных пиков нет, текущую поправку можно убрать."}
        {:else}{cuts.some(Boolean)?"Включена.":"Выключена."} Убирает гул и резкие частоты, эквалайзер сохранится. Перед замером остановите музыку — прозвучит короткий сигнал.{/if}
      </small>
    </div>
  </div>
</section>
<section class="sec">
  <div class="sec-h"><h2>Поправка по частотам</h2></div>
  <div class="sec-b">
    {#each (proposal || cuts) as n,i}
      <div class="f">
        <label for={"room-band-"+i}>{[100,200,400,800,1600][i]} Гц</label>
        <SettingRange id={"room-band-"+i} label={[100,200,400,800,1600][i]+" Гц"} min={-6} max={0} step={1} value={n}
          format={(value) => value + " дБ"} disabled={!!busy || pending.has("room_eq")}
          onchange={(value)=>{
            manual=true;
            proposal ??= [...cuts];
            proposal[i]=value;
          }}/>
      </div>
    {/each}
    {#if changed}
      <div class="f">
        <label for="room-apply">Новая поправка</label>
        <span class="ctl">
          <button class="btn ghost" onclick={()=>proposal=null}>Отмена</button>
          <button id="room-apply" class="btn primary" disabled={pending.has("room_eq")} onclick={()=>apply([...proposal])}>Применить</button>
        </span>
      </div>
    {/if}
  </div>
</section>
{#if group && group.mode!=="off"}
  <section class="sec">
    <div class="sec-h"><h2>Музыка на двух колонках</h2></div>
    <div class="sec-b">
      <div class="f">
        <label for="room-delay">Сдвиг звука</label>
        <SettingRange id="room-delay" label="Сдвиг звука" min={-120} max={120} step={5} value={delay}
          format={(value) => value + " мс"} disabled={!!busy}
          onchange={(value) => { delay = value; return action("delay"); }} />
        <small>Если звук на колонках расходится, подвиньте ползунок до совпадения.</small>
      </div>
      <div class="f">
        <label for="room-sync-volume">Синхронизация громкости</label>
        <SettingSelect id="room-sync-volume" label="Синхронизация громкости"
          value={Boolean(group.sync_volume)}
          disabled={!!busy}
          onchange={(next) => action("sync_volume", next)} />
        <small>Менять громкость сразу на всех колонках группы — с кнопок, голосом и из панели.</small>
      </div>
    </div>
  </section>
{/if}
