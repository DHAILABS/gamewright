// Constrain each camera to a small inspection arc in this crowded workshop.
// Name, look-at point (m), initial azimuth, elevation, distance, film time.
const stations = [
    ['Cold room', [0,1.53,-.46], .12,.32,4.9, 4.2],
    ['Microscope', [-1.08,1.45,-.81], -.79,.42,.633, 16.9],
    ['Pressure dials', [-1.414,.8,-1.28], -.33,.16,.71, 2.3],
    ['Glass vials', [-.79,1.238,-.71], 2.75,.39,.35, 17.4],
    ['Moth mechanism', [2.125,1.572,-.44], -.31,.17,.775, 10.8],
    ['Control desk', [2.641,1.461,-.22], .39,.26,.74, 11.3],
    ['Optical tank', [1.649,1.39,-2.53], -.4,.07,.6, 7.3],
    ['Welding tip', [-.303,1.466,-.12], .55,.27,.38, 25],
    ['Rib assembly', [0,1.26,-.16], -.67,-.19,.79, 28.7],
    ['Twin lenses', [0,1.84,-.15], .55,.02,.43, 34.9],
    ['Mask seam', [0,1.86,-.135], -.53,.17,.53, 39.3],
    ['Awakening', [-.06,1.86,-.08], .95,-.18,.63, 49.7]
];
const station = el('station');
stations.forEach(([name],i) => station.add(new Option(name, String(i+1))));
let orbit = null, grab;
const clamp = (x, min, max) => Math.max(min, Math.min(max,x));
function setStation(index) {
    station.value=String(index);
    orbit=null;
    if (index) {
        const [,target,yaw,pitch,radius,t]=stations[index-1];
        orbit={target,yaw,pitch,radius,x:0,y:0,zoom:1};
        film.pause();
        seek(t);
    }
    canvas.classList.toggle('orbit', !!orbit);
    if (enabled) edit();
}
station.onchange = () => setStation(+station.value);
canvas.onpointerdown = e => {
    if (!orbit) return;
    canvas.setPointerCapture(e.pointerId);
    grab={x:e.clientX,y:e.clientY,startX:orbit.x,startY:orbit.y};
};
canvas.onlostpointercapture = () => grab=null;
canvas.onpointermove = e => {
    if (!grab || !orbit) return;
    const scale=2.8/canvas.clientWidth;
    orbit.x=clamp(grab.startX+(e.clientX-grab.x)*scale,-.85,.85);
    orbit.y=clamp(grab.startY+(e.clientY-grab.y)*scale,-.65,.65);
    edit();
};
canvas.onwheel = e => {
    if (!orbit) return;
    e.preventDefault();
    orbit.zoom=clamp(orbit.zoom*Math.exp(e.deltaY*.001),.59,1.24);
    edit();
};
function placeCamera(frame) {
    const {sin,cos,tan,PI}=Math;
    const {target,yaw,pitch,radius,x,y,zoom}=orbit;
    const a=yaw+x,b=clamp(pitch+y,-1.23,1.23), distance=radius*zoom;
    const right=[cos(a),0,-sin(a)];
    const up=[sin(a)*sin(b),cos(b),cos(a)*sin(b)];
    const forward=[sin(a)*cos(b),-sin(b),cos(a)*cos(b)];
    const eye=target.map((v,i)=>v-forward[i]*distance);
    const offset=v=>-v.reduce((sum,t,i)=>sum+eye[i]*t,0);
    const fy=tan(19*PI/180),fx=fy*16/9, near=.006, z=44/(44-near);
    // Column-major left-handed projection matching Frame::set_lens.
    for (let i=0;i<3;i++) frame.set([right[i]/fx,up[i]/fy,z*forward[i],forward[i]],i*4);
    frame.set([offset(right)/fx,offset(up)/fy,z*(offset(forward)-near),offset(forward),...eye],12);
    frame.copyWithin(1556,0,19);
    frame.set(right,3128);
    frame.set(up,3132);
    frame.set([distance,.002,fx,fy],3148);
}
