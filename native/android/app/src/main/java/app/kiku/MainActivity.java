package app.kiku;

import android.Manifest;
import android.app.*;
import android.content.*;
import android.content.pm.PackageManager;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.*;
import android.speech.*;
import android.view.*;
import android.widget.*;
import org.json.*;
import java.util.*;
import java.util.concurrent.*;

/** Native Android UI. Speech is started only by an explicit microphone tap. */
public class MainActivity extends Activity implements RecognitionListener {
    final int PAPER=Color.rgb(247,245,238), INK=Color.rgb(32,52,43), GREEN=Color.rgb(73,116,91), MUTED=Color.rgb(111,119,109);
    LinearLayout root, body, tabs; TextView status; EditText input; Button microphone;
    SpeechRecognizer speech; boolean listening, destroyed; String screen="Listen";
    final ExecutorService worker=Executors.newSingleThreadExecutor();
    final ArrayList<String> records=new ArrayList<>(), phrases=new ArrayList<>(); int reviewIndex=0; boolean revealed=false;
    @Override public void onCreate(Bundle state) { super.onCreate(state); load("records",records); load("phrases",phrases); show("Listen"); }
    int dp(int n){return (int)(n*getResources().getDisplayMetrics().density);}
    TextView text(String s,int size,int color){TextView t=new TextView(this);t.setText(s);t.setTextSize(size);t.setTextColor(color);t.setPadding(0,dp(5),0,dp(8));return t;}
    GradientDrawable bg(int color,int radius){GradientDrawable d=new GradientDrawable();d.setColor(color);d.setCornerRadius(dp(radius));return d;}
    Button button(String label,Runnable action){Button b=new Button(this);b.setText(label);b.setAllCaps(false);b.setTextColor(INK);b.setBackgroundTintList(android.content.res.ColorStateList.valueOf(Color.rgb(231,236,223)));b.setOnClickListener(v->action.run());return b;}
    void heading(String label,String detail){TextView h=text(label,30,INK);h.setTypeface(null,Typeface.BOLD);body.addView(h);body.addView(text(detail,15,MUTED));}
    void show(String name){
        if(listening) stopSpeech();screen=name;root=new LinearLayout(this);root.setOrientation(1);root.setPadding(dp(22),dp(14),dp(22),dp(12));root.setBackgroundColor(PAPER);
        root.setFitsSystemWindows(true);setContentView(root);
        LinearLayout brand=new LinearLayout(this);brand.setGravity(Gravity.CENTER_VERTICAL);TextView logo=text("きく  Kiku",23,GREEN);logo.setTypeface(null,Typeface.BOLD);brand.addView(logo,new LinearLayout.LayoutParams(0,-2,1));brand.addView(button("About",this::about));root.addView(brand);
        ScrollView scroll=new ScrollView(this);body=new LinearLayout(this);body.setOrientation(1);body.setPadding(0,dp(20),0,dp(18));scroll.addView(body);root.addView(scroll,new LinearLayout.LayoutParams(-1,0,1));
        tabs=new LinearLayout(this);for(String tab:new String[]{"Listen","Read","Record","Saved","Review"}){Button b=button(tab,()->show(tab));b.setTextSize(11);b.setMinWidth(0);b.setPadding(0,0,0,0);if(tab.equals(name))b.setTextColor(GREEN);tabs.addView(b,new LinearLayout.LayoutParams(0,dp(50),1));}root.addView(tabs);
        switch(name){case "Listen": listenPage();break;case "Read":readPage();break;case "Record":recordPage();break;case "Saved":savedPage();break;default:reviewPage();}
    }
    void listenPage(){heading("A little closer to Japanese.","Listen, collect a phrase, and make it yours.");
        TextView hero=text("聞く",88,GREEN);hero.setGravity(Gravity.CENTER);hero.setPadding(0,dp(30),0,dp(20));body.addView(hero);
        status=text("Ready when you are",18,INK);status.setGravity(Gravity.CENTER);body.addView(status);
        body.addView(text("Tap Start, speak Japanese, then tap Stop. Your device’s speech service may use the internet.",15,MUTED));
        microphone=button("●  Start listening",this::toggleSpeech);body.addView(microphone);
        body.addView(button("Stop listening",this::stopSpeech));
        body.addView(text("Transcripts appear in Record. Audio is not saved.",13,MUTED));}
    void readPage(){heading("Read at your pace.","Paste a Japanese phrase to see its reading and meaning.");input=new EditText(this);input.setTextColor(INK);input.setTextSize(23);input.setHint("今日はいい天気ですね。");input.setMinLines(3);input.setGravity(Gravity.TOP);input.setBackground(bg(Color.WHITE,16));input.setPadding(dp(16),dp(16),dp(16),dp(16));body.addView(input,new LinearLayout.LayoutParams(-1,dp(150)));body.addView(button("Find the reading",()->analyze(input.getText().toString())));}
    void analyze(String source){String value=source.trim();if(value.isEmpty()){toast("Add some Japanese text first.");return;}LinearLayout target=body;TextView loading=text("Finding the reading…",15,MUTED);target.addView(loading);worker.execute(()->{String result;try{result=Reader.read(value);}catch(Throwable e){result=null;}String output=result;runOnUiThread(()->{if(destroyed)return;target.removeView(loading);if(output==null){target.addView(text("The Japanese reader could not load. Please reinstall the complete app package.",15,MUTED));return;}boolean any=false;for(String row:output.split("\n")){if(row.startsWith("@")||row.trim().isEmpty())continue;String[] p=row.split("\t",-1);if(p.length<2)continue;any=true;card(target,p); }if(!any)target.addView(text("No reading found. Try a shorter Japanese phrase.",15,MUTED));target.addView(button("Save original phrase",()->savePhrase(value)));});});}
    void card(LinearLayout target,String[] p){LinearLayout box=new LinearLayout(this);box.setOrientation(1);box.setPadding(dp(16),dp(12),dp(16),dp(12));box.setBackground(bg(Color.WHITE,16));LinearLayout.LayoutParams lp=new LinearLayout.LayoutParams(-1,-2);lp.setMargins(0,dp(10),0,0);target.addView(box,lp);box.addView(text(p[0],27,INK));for(int i=1;i<p.length;i++)if(!p[i].isEmpty())box.addView(text(p[i],i==1?18:14,i==1?GREEN:MUTED));box.addView(button("+ Save phrase",()->savePhrase(p[0])));}
    void recordPage(){heading("Your listening journal.","Japanese transcripts from your microphone sessions.");if(records.isEmpty())body.addView(text("Your first conversation starts in Listen.",17,MUTED));for(int i=records.size()-1;i>=0;i--){String r=records.get(i);body.addView(text(r,23,INK));body.addView(button("Read this transcript",()->{show("Read");input.setText(r);analyze(r);}));}if(!records.isEmpty())body.addView(button("Clear transcripts",()->new AlertDialog.Builder(this).setMessage("Delete all saved transcripts?").setNegativeButton("Keep",null).setPositiveButton("Delete",(d,w)->{records.clear();persist("records",records);show("Record");}).show()));}
    void savedPage(){heading("Words worth keeping.",phrases.size()+" phrases in your collection");if(phrases.isEmpty())body.addView(text("Save a phrase from a reading to find it here.",17,MUTED));for(String p:new ArrayList<>(phrases)){body.addView(text(p,24,INK));LinearLayout row=new LinearLayout(this);row.addView(button("Read",()->{show("Read");input.setText(p);analyze(p);}));row.addView(button("Remove",()->{phrases.remove(p);persist("phrases",phrases);show("Saved");}));body.addView(row);}}
    void reviewPage(){heading("A moment to remember.","Read the phrase aloud, then reveal its reading.");if(phrases.isEmpty()){body.addView(text("Save a few phrases to begin your review.",18,MUTED));return;}reviewIndex=Math.floorMod(reviewIndex,phrases.size());String p=phrases.get(reviewIndex);body.addView(text((reviewIndex+1)+" / "+phrases.size(),14,MUTED));TextView prompt=text(p,36,INK);prompt.setPadding(0,dp(36),0,dp(36));body.addView(prompt);body.addView(button("Reveal reading",()->analyze(p)));body.addView(button("Practice again",()->{reviewIndex++;show("Review");}));body.addView(button("Remembered • Next",()->{reviewIndex++;show("Review");}));}
    void savePhrase(String p){if(!phrases.contains(p)){phrases.add(p);persist("phrases",phrases);}toast("Saved to your phrases");}
    void load(String key,ArrayList<String> list){try{JSONArray a=new JSONArray(getPreferences(0).getString(key,"[]"));for(int i=0;i<a.length();i++)list.add(a.getString(i));}catch(JSONException ignored){}}
    void persist(String key,ArrayList<String> list){getPreferences(0).edit().putString(key,new JSONArray(list).toString()).apply();}
    void toast(String s){Toast.makeText(this,s,Toast.LENGTH_SHORT).show();}
    void toggleSpeech(){if(listening){stopSpeech();return;}if(checkSelfPermission(Manifest.permission.RECORD_AUDIO)!=PackageManager.PERMISSION_GRANTED){requestPermissions(new String[]{Manifest.permission.RECORD_AUDIO},7);return;}startSpeech();}
    void startSpeech(){if(!SpeechRecognizer.isRecognitionAvailable(this)){status.setText("Install or enable a speech recognition service to listen.");return;}if(speech==null){speech=SpeechRecognizer.createSpeechRecognizer(this);speech.setRecognitionListener(this);}Intent i=new Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH);i.putExtra(RecognizerIntent.EXTRA_LANGUAGE,"ja-JP");i.putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL,RecognizerIntent.LANGUAGE_MODEL_FREE_FORM);i.putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS,true);listening=true;microphone.setText("Listening…");status.setText("Speak Japanese now");speech.startListening(i);}
    void stopSpeech(){if(speech!=null&&listening){listening=false;speech.stopListening();if(microphone!=null)microphone.setText("●  Start listening");if(status!=null)status.setText("Finishing transcript…");}}
    @Override public void onRequestPermissionsResult(int request,String[] permissions,int[] grants){super.onRequestPermissionsResult(request,permissions,grants);if(request==7&&grants.length>0&&grants[0]==PackageManager.PERMISSION_GRANTED&&screen.equals("Listen"))startSpeech();else toast("Microphone permission is needed to listen.");}
    public void onReadyForSpeech(Bundle b){} public void onBeginningOfSpeech(){} public void onRmsChanged(float r){} public void onBufferReceived(byte[] b){} public void onEvent(int e,Bundle b){}
    public void onEndOfSpeech(){listening=false;if(microphone!=null)microphone.setText("●  Start listening");}
    public void onError(int error){listening=false;if(microphone!=null)microphone.setText("●  Start listening");if(status!=null)status.setText(error==SpeechRecognizer.ERROR_NO_MATCH||error==SpeechRecognizer.ERROR_SPEECH_TIMEOUT?"No speech recognized. Tap Start to try again.":"Speech service unavailable ("+error+"). Tap Start to retry.");}
    public void onPartialResults(Bundle b){ArrayList<String> a=b.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION);if(a!=null&&!a.isEmpty()&&status!=null)status.setText(a.get(0));}
    public void onResults(Bundle b){listening=false;ArrayList<String> a=b.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION);if(a!=null&&!a.isEmpty()){records.add(a.get(0));persist("records",records);if(status!=null)status.setText(a.get(0));toast("Transcript saved in Record");}if(microphone!=null)microphone.setText("●  Start listening");}
    void about(){String credits;try(java.io.InputStream in=getAssets().open("credits.txt")){java.io.ByteArrayOutputStream bytes=new java.io.ByteArrayOutputStream();byte[] buffer=new byte[4096];int count;while((count=in.read(buffer))!=-1)bytes.write(buffer,0,count);credits=new String(bytes.toByteArray(),java.nio.charset.StandardCharsets.UTF_8);}catch(Exception e){credits="Kiku • Native Japanese companion\nJapanese readings powered by the bundled Kiku dictionary engine.";}TextView t=text(credits,14,INK);t.setPadding(dp(20),dp(12),dp(20),dp(12));ScrollView s=new ScrollView(this);s.addView(t);new AlertDialog.Builder(this).setTitle("Kiku · Credits & licenses").setView(s).setPositiveButton("Close",null).show();}
    @Override protected void onPause(){super.onPause();if(speech!=null){speech.cancel();listening=false;if(microphone!=null)microphone.setText("●  Start listening");}}
    @Override protected void onDestroy(){destroyed=true;if(speech!=null)speech.destroy();worker.shutdownNow();super.onDestroy();}
}

