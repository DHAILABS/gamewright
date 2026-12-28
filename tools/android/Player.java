package dev.gamewright;

import android.app.Activity;
import android.content.res.AssetFileDescriptor;
import android.graphics.*;
import android.graphics.drawable.GradientDrawable;
import android.media.AudioAttributes;
import android.media.SoundPool;
import android.opengl.GLES30;
import android.opengl.GLSurfaceView;
import android.os.Bundle;
import android.util.Log;
import android.view.*;
import android.widget.*;
import java.io.IOException;
import javax.microedition.khronos.egl.EGLConfig;
import javax.microedition.khronos.opengles.GL10;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** A single GL thread owns the Rust game. Android owns lifecycle, input, audio and HUD. */
public final class Player extends Activity implements GLSurfaceView.Renderer {
    static { System.loadLibrary("game"); }
    private static native String draw(int w, int h, float dt, float x, float z,
                                      float yaw, float pitch, int flags);
    private static final int GOLD=0xfff5d49a, WHITE=0xfffff9ec, TEAL=0xff83fff3;
    private static final int SPRINT=1, ACTION=2, RESTART=4, REPLAY=8, CONTEXT=16;
    private static final String TAG="Gamewright";
    private final Controls input = new Controls();
    private GLSurfaceView surface;
    private Stick stick;
    private FrameLayout hud;
    private TextView title, gems, task, hints, message;
    private Icon sound;
    private Button watch, again, resume, demo;
    private LinearLayout menu;
    private SoundPool audio;
    private int pickup, win, collected;
    private boolean unmuted, available, finished, error;
    private volatile boolean paused, replay;
    private volatile int generation;
    // Accessed only on the GL thread.
    private int width, height;
    private long last;
    private boolean newContext;

    private int dp(float n) { return Math.round(n*getResources().getDisplayMetrics().density); }

    private TextView text(int sp, int color, boolean serif) {
        TextView t = new TextView(this);
        t.setTextSize(sp);
        t.setTextColor(color);
        t.setTypeface(serif ? Typeface.SERIF : Typeface.SANS_SERIF);
        t.setShadowLayer(dp(3),0,dp(1),0xff000000);
        t.setGravity(Gravity.CENTER);
        return t;
    }

    private Button button(String label, View.OnClickListener click) {
        Button b = new Button(this);
        b.setText(label);
        b.setAllCaps(false);
        b.setTextSize(13);
        b.setTextColor(GOLD);
        b.setMinWidth(dp(48));
        b.setMinHeight(dp(46));
        b.setPadding(dp(13),0,dp(13),0);
        GradientDrawable bg = new GradientDrawable();
        bg.setColor(0xd2091724);
        bg.setStroke(dp(1),0x99e8c68a);
        bg.setCornerRadius(dp(8));
        b.setBackground(bg);
        b.setOnClickListener(click);
        return b;
    }

    private void anchor(View v, int gravity, int x, int y) {
        FrameLayout.LayoutParams p = new FrameLayout.LayoutParams(-2,-2,gravity);
        p.setMargins(dp(x),dp(y),dp(x),dp(y));
        hud.addView(v,p);
    }

    // Fix the bounds of the two touch targets independently of the system
    // button style and font size. Use paths to avoid device-specific glyphs.
    private final class Icon extends Button {
        private final boolean speaker;
        private final Paint pen=new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Path horn=new Path();

        Icon(boolean speaker,String description,int right,View.OnClickListener click) {
            super(Player.this);
            this.speaker=speaker;
            setBackground(null);
            setContentDescription(description);
            setOnClickListener(click);
            FrameLayout.LayoutParams pos=new FrameLayout.LayoutParams(dp(48),dp(48),Gravity.TOP|Gravity.END);
            pos.setMargins(0,dp(10),dp(right),0);
            hud.addView(this,pos);
            horn.moveTo(-10,-3);
            horn.lineTo(-6,-3);
            horn.lineTo(0,-8);
            horn.lineTo(0,8);
            horn.lineTo(-6,3);
            horn.lineTo(-10,3);
            horn.close();
        }
        @Override protected void onDraw(Canvas c) {
            c.translate(getWidth()/2f,getHeight()/2f);
            c.scale(getWidth()/48f,getHeight()/48f);
            pen.setStyle(Paint.Style.FILL);
            pen.setColor(isPressed() ? 0xf2475660 : 0xe6091724);
            c.drawCircle(0,0,21,pen);
            pen.setStyle(Paint.Style.STROKE);
            pen.setStrokeWidth(1);
            pen.setColor(isFocused() ? GOLD : 0xb2e8c68a);
            c.drawCircle(0,0,21,pen);
            pen.setColor(speaker && unmuted ? TEAL : GOLD);
            if(!speaker) {
                pen.setStrokeWidth(3);
                c.drawLine(-4,-7,-4,7,pen);
                c.drawLine(4,-7,4,7,pen);
            } else {
                pen.setStrokeWidth(1.7f);
                c.drawPath(horn,pen);
                if(unmuted) {
                    c.drawArc(-6,-6,6,6,-48,96,false,pen);
                    c.drawArc(-10,-10,10,10,-48,96,false,pen);
                } else {
                    c.drawLine(4,-3,10,3,pen);
                    c.drawLine(4,3,10,-3,pen);
                }
            }
        }
    }

    private void shade(int gravity, int height) {
        View v = new View(this);
        v.setBackground(new GradientDrawable(gravity==Gravity.TOP ?
            GradientDrawable.Orientation.TOP_BOTTOM : GradientDrawable.Orientation.BOTTOM_TOP,
            new int[]{0xeb06131f,0x8506131f,0x0006131f}));
        hud.addView(v,new FrameLayout.LayoutParams(-1,dp(height),gravity));
    }

    private void createHud(FrameLayout root) {
        hud=new FrameLayout(this);
        root.addView(hud);
        hud.setOnApplyWindowInsetsListener((v,insets)->{
            v.setPadding(insets.getSystemWindowInsetLeft(),insets.getSystemWindowInsetTop(),
                         insets.getSystemWindowInsetRight(),insets.getSystemWindowInsetBottom());
            return insets;
        });
        shade(Gravity.TOP,150);
        shade(Gravity.BOTTOM,102);
        TextView brand=text(10,GOLD,false);
        brand.setLetterSpacing(.22f);
        brand.setText("GAMEWRIGHT");
        anchor(brand,Gravity.TOP|Gravity.START,16,15);
        title=text(20,WHITE,true);
        title.setMaxLines(1);
        title.setEllipsize(android.text.TextUtils.TruncateAt.END);
        anchor(title,Gravity.TOP|Gravity.START,16,29);
        gems=text(18,GOLD,false);
        anchor(gems,Gravity.TOP|Gravity.CENTER_HORIZONTAL,0,64);
        task=text(17,WHITE,true);
        task.setText("Opening…");
        anchor(task,Gravity.TOP|Gravity.CENTER_HORIZONTAL,6,91);
        hints=text(12,WHITE,false);
        hints.setText("Left to move  ·  Right to look");
        anchor(hints,Gravity.BOTTOM|Gravity.START,14,29);
        sound=new Icon(true,"Enable sound",70,v->toggleSound());
        new Icon(false,"Pause",12,v->pauseGame());
        watch=button("▶  Watch run",v->restart(!replay));
        watch.setVisibility(View.GONE);
        anchor(watch,Gravity.BOTTOM|Gravity.END,12,12);
        stick=new Stick();
        hud.addView(stick);

        menu=new LinearLayout(this);
        menu.setOrientation(LinearLayout.VERTICAL);
        menu.setGravity(Gravity.CENTER);
        menu.setBackgroundColor(0xd805121e);
        menu.setClickable(true);
        menu.setVisibility(View.GONE);
        message=text(30,WHITE,true);
        message.setPadding(dp(16),dp(8),dp(16),dp(14));
        menu.addView(message);
        resume=button("Resume",v->resumeGame());
        again=button("Restart",v->restart(false));
        demo=button("Watch run",v->restart(true));
        for(Button b:new Button[]{resume,again,demo}) {
            LinearLayout.LayoutParams lp=new LinearLayout.LayoutParams(dp(182),dp(46));
            lp.setMargins(0,dp(6),0,0);
            menu.addView(b,lp);
        }
        root.addView(menu);
        hud.addOnLayoutChangeListener((v,l,t,r,b,ol,ot,or,ob)->{
            boolean wide=r-l>dp(570);
            hints.setMaxWidth(Math.max(dp(100),r-l-dp(148)));
            title.setMaxWidth(Math.max(dp(90),wide ? (r-l)/4 : r-l-dp(150)));
            for(TextView info:new TextView[]{gems,task}) {
                FrameLayout.LayoutParams p=(FrameLayout.LayoutParams)info.getLayoutParams();
                int margin=dp((wide?10:64)+(info==task?27:0));
                if (p.topMargin!=margin) { p.topMargin=margin; info.setLayoutParams(p); }
            }
        });
    }

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        surface=new GLSurfaceView(this);
        surface.setEGLContextClientVersion(3);
        surface.setEGLConfigChooser((egl,display)->{
            EGLConfig[] chosen=new EGLConfig[1];
            int[] count=new int[1];
            for(int samples:new int[]{4,2,0}) {
                // EGL_OPENGL_ES3_BIT, EGL_WINDOW_BIT, RGB8 and a depth buffer.
                int[] spec={0x3040,0x40, 0x3033,4, 0x3024,8, 0x3023,8, 0x3022,8,
                            0x3025,16, 0x3031,samples, 0x3038};
                if(egl.eglChooseConfig(display,spec,chosen,1,count) && count[0]>0) return chosen[0];
            }
            throw new IllegalStateException("No OpenGL ES 3 window configuration");
        });
        FrameLayout root=new FrameLayout(this);
        root.addView(surface);
        createHud(root);
        surface.setOnTouchListener((v,event)->input.touch(event,v.getWidth()));
        setContentView(root);
        AudioAttributes attrs=new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_GAME).build();
        audio=new SoundPool.Builder().setMaxStreams(3).setAudioAttributes(attrs).build();
        try {
            pickup=load("pickup.wav");
            win=load("win.wav");
        } catch(IOException ex) {
            sound.setVisibility(View.GONE);
            Log.w(TAG,"Audio unavailable",ex);
        }
        surface.setRenderer(this);
    }

    private int load(String file) throws IOException {
        try(AssetFileDescriptor asset=getAssets().openFd(file)) {return audio.load(asset,1);}
    }

    private void toggleSound() {
        unmuted=!unmuted;
        sound.invalidate();
        sound.setContentDescription(unmuted ? "Mute sound" : "Enable sound");
        if(unmuted) audio.play(pickup,1,1,1,0,1);
        else audio.autoPause();
    }

    @Override public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if(focused) getWindow().getDecorView().setSystemUiVisibility(
            View.SYSTEM_UI_FLAG_FULLSCREEN|View.SYSTEM_UI_FLAG_HIDE_NAVIGATION|
            View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY|View.SYSTEM_UI_FLAG_LAYOUT_STABLE|
            View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION|View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN);
        else input.clear();
    }

    @Override protected void onPause() {
        pauseGame();
        surface.onPause();
        audio.autoPause();
        super.onPause();
    }
    @Override protected void onResume() {
        super.onResume();
        surface.onResume();
    }
    @Override protected void onDestroy() {
        audio.release();
        super.onDestroy();
    }
    @Override public void onBackPressed() {
        if(paused || finished || error) finish();
        else pauseGame();
    }

    private void showMenu(String label) {
        input.clear();
        surface.setRenderMode(GLSurfaceView.RENDERMODE_WHEN_DIRTY);
        hud.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        message.setText(label);
        menu.setVisibility(View.VISIBLE);
        resume.setVisibility(finished||error ? View.GONE : View.VISIBLE);
        again.setVisibility(error ? View.GONE : View.VISIBLE);
        demo.setVisibility(available&&!error ? View.VISIBLE : View.GONE);
    }
    private void pauseGame() {
        if(paused || finished || error) return;
        paused=true;
        showMenu("Paused");
    }
    private void resumeGame() {
        input.clear();
        hud.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_AUTO);
        menu.setVisibility(View.GONE);
        paused=false;
        surface.setRenderMode(GLSurfaceView.RENDERMODE_CONTINUOUSLY);
    }
    private void restart(boolean auto) {
        input.restart(auto);
        finished=false;
        collected=0;
        hints.setVisibility(auto ? View.GONE : View.VISIBLE);
        watch.setText(auto ? "Play yourself" : "▶  Watch run");
        resumeGame();
    }

    private void status(String data,int epoch) {
        if(isDestroyed() || epoch!=generation || error) return;
        try {
            JSONObject state=new JSONObject(data);
            Log.i(TAG,"HUD "+data);
            if(state.has("error")) throw new JSONException(state.getString("error"));
            title.setText(state.getString("title"));
            available=state.getBoolean("replay");
            watch.setVisibility(available ? View.VISIBLE : View.GONE);
            demo.setVisibility(available ? View.VISIBLE : View.GONE);
            task.setText(state.getString("task"));
            JSONArray progress=state.getJSONArray("progress");
            int n=0;
            StringBuilder marks=new StringBuilder();
            for(int i=0;i<progress.length();++i) {
                boolean on=progress.getBoolean(i);
                n+=on ? 1 : 0;
                if(i>0) marks.append("   ");
                marks.append(on ? "◆" : "◇");
            }
            gems.setText(marks);
            gems.setTextColor(n>0 ? TEAL : GOLD);
            gems.setContentDescription(n+" of "+progress.length());
            finished=state.getBoolean("complete");
            if(unmuted && !paused && (n>collected || finished)) {
                audio.play(finished ? win : pickup,1,1,1,0,1);
            }
            collected=n;
            if(finished) showMenu(state.getString("finish"));
        } catch(JSONException ex) {
            error=true;
            Log.e(TAG,"Game failed",ex);
            showMenu(ex.getMessage());
        }
    }
    @Override public void onSurfaceCreated(GL10 unused,EGLConfig config) {
        Log.i(TAG, "Surface "+GLES30.glGetString(GLES30.GL_RENDERER));
        newContext=true;
        last=0;
    }
    @Override public void onSurfaceChanged(GL10 unused,int w,int h) {
        width=w;
        height=h;
        last=0;
    }
    @Override public void onDrawFrame(GL10 unused) {
        float x,z,yaw,pitch,dt;
        int flags,epoch;
        synchronized(input) {
            long now=System.nanoTime();
            dt=paused || input.freeze || last==0 ? 0f :
                Math.min(replay ? 1f : .1f,(now-last)*1e-9f);
            last=now;
            epoch=generation;
            flags=input.pending | (replay?REPLAY:0) | (newContext?CONTEXT:0) | (input.run?SPRINT:0);
            newContext=false;
            x=input.dx;
            z=input.dz;
            yaw=input.yaw;
            pitch=input.pitch;
            input.pending=0;
            input.freeze=false;
            input.yaw=input.pitch=0;
        }
        String data=draw(width,height,dt,x,z,yaw,pitch,flags);
        if(data!=null) runOnUiThread(()->status(data,epoch));
    }

    private final class Controls {
        int left=-1,right=-1,pending=RESTART;
        float startX,startY,prevX,prevY,dx,dz,yaw,pitch;
        long rightStart;
        float drag;
        boolean freeze=true,run;
        synchronized void clear() {
            left=right=-1;
            dx=dz=yaw=pitch=0;
            run=false;
            freeze=true;
            pending&=RESTART;
            stick.invalidate();
        }
        synchronized void restart(boolean auto) {
            generation++;
            replay=auto;
            pending=RESTART;
        }
        synchronized boolean touch(MotionEvent e,int width) {
            if(paused || replay || finished || error) return true;
            int action=e.getActionMasked(), index=e.getActionIndex();
            int id=e.getPointerId(index);
            float x=e.getX(index),y=e.getY(index);
            if(action==MotionEvent.ACTION_CANCEL) {
                clear();
            } else if(action==MotionEvent.ACTION_DOWN || action==MotionEvent.ACTION_POINTER_DOWN) {
                if(x<width/2f && left<0) {
                    left=id;
                    startX=x;
                    startY=y;
                } else if(x>=width/2f && right<0) {
                    right=id;
                    rightStart=e.getEventTime();
                    drag=0;
                    prevX=x;
                    prevY=y;
                }
            } else if(action==MotionEvent.ACTION_UP || action==MotionEvent.ACTION_POINTER_UP) {
                if(id==left) {left=-1; dx=dz=0; run=false;}
                if(id==right) {
                    if(drag<dp(6) && e.getEventTime()-rightStart<175) pending|=ACTION;
                    right=-1;
                }
            } else if(action==MotionEvent.ACTION_MOVE) {
                for(int i=0; i<e.getPointerCount(); ++i) {
                    float px=e.getX(i),py=e.getY(i);
                    if(e.getPointerId(i)==left) {
                        float vx=px-startX, vz=py-startY;
                        float distance=(float)Math.hypot(vx,vz);
                        float radius=Math.max(distance,dp(38));
                        dx=vx/radius;
                        dz=vz/radius;
                        run=distance>dp(88);
                    } else if(e.getPointerId(i)==right) {
                        float scale=.007f/getResources().getDisplayMetrics().density;
                        drag+=Math.hypot(px-prevX,py-prevY);
                        yaw+=(px-prevX)*scale;
                        pitch-=(py-prevY)*scale;
                        prevX=px;
                        prevY=py;
                    }
                }
            }
            stick.invalidate();
            return true;
        }
    }

    private final class Stick extends View {
        final Paint pen=new Paint(Paint.ANTI_ALIAS_FLAG);
        Stick() {super(Player.this);}
        @Override protected void onDraw(Canvas canvas) {
            if(input.left<0) return;
            float x=input.startX,y=input.startY;
            pen.setColor(0x79071724);
            pen.setStyle(Paint.Style.FILL);
            canvas.drawCircle(x,y,dp(40),pen);
            pen.setStyle(Paint.Style.STROKE);
            pen.setStrokeWidth(dp(1));
            pen.setColor(input.run ? TEAL : GOLD);
            canvas.drawCircle(x,y,dp(40),pen);
            pen.setStyle(Paint.Style.FILL);
            canvas.drawCircle(x+dp(26)*input.dx,y+dp(26)*input.dz,dp(14),pen);
        }
    }
}
