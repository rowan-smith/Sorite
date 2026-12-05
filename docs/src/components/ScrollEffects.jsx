import React, {useEffect,useRef} from 'react';

// Progressive enhancement: content remains visible without JS or motion.
export default function ScrollEffects({children}) {
  const root=useRef(null);
  useEffect(()=>{
    const el=root.current;
    if(!el) return;
    const motion=window.matchMedia('(prefers-reduced-motion: reduce)');
    let observer=null;
    let frame=null;
    const reset=()=>{
      observer?.disconnect();
      observer=null;
      if(frame!==null) cancelAnimationFrame(frame);
      frame=null;
      el.classList.remove('ax-motion');
      el.style.removeProperty('--scroll-progress');
      el.querySelectorAll('[data-reveal]').forEach(node=>node.classList.remove('ax-pending'));
    };
    const paint=()=>{
      frame=null;
      const height=document.documentElement.scrollHeight-window.innerHeight;
      el.style.setProperty('--scroll-progress',String(height>0?Math.max(0,Math.min(1,window.scrollY/height)):0));
    };
    const scroll=()=>{if(!motion.matches && frame===null) frame=requestAnimationFrame(paint);};
    const setup=()=>{
      reset();
      if(motion.matches) return;
      el.classList.add('ax-motion');
      if('IntersectionObserver' in window){
        observer=new IntersectionObserver(entries=>{
          entries.forEach(entry=>{
            if(entry.isIntersecting){entry.target.classList.remove('ax-pending');observer.unobserve(entry.target);}
          });
        },{threshold:0.08});
        el.querySelectorAll('[data-reveal]').forEach(node=>{
          if(node.getBoundingClientRect().top>window.innerHeight) {node.classList.add('ax-pending');observer.observe(node);}
        });
      }
      scroll();
    };
    setup();
    window.addEventListener('scroll',scroll,{passive:true});
    window.addEventListener('resize',scroll,{passive:true});
    motion.addEventListener('change',setup);
    return ()=>{reset();window.removeEventListener('scroll',scroll);window.removeEventListener('resize',scroll);motion.removeEventListener('change',setup);};
  },[]);
  return <div ref={root} className="ax-scroll"><div className="ax-scroll-progress" aria-hidden="true"/>{children}</div>;
}
