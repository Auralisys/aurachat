package dev.aurachat.agent_shortcuts;

import android.content.Context;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import androidx.annotation.NonNull;
import androidx.core.app.Person;
import androidx.core.content.pm.ShortcutInfoCompat;
import androidx.core.content.pm.ShortcutManagerCompat;
import androidx.core.graphics.drawable.IconCompat;
import io.flutter.embedding.engine.plugins.FlutterPlugin;
import io.flutter.plugin.common.MethodCall;
import io.flutter.plugin.common.MethodChannel;

/**
 * Long-lived conversation shortcuts. Registered in every engine (also the background ones that draw
 * data-only pushes and handle «Rispondi»), so a notification can name its shortcut wherever it is
 * drawn.
 */
public class AgentShortcutsPlugin implements FlutterPlugin, MethodChannel.MethodCallHandler {
  // Same action and extras as the notifications of flutter_local_notifications: opening the
  // shortcut reaches the app like a tap on the agent's notification.
  private static final String SELECT_NOTIFICATION = "SELECT_NOTIFICATION";
  private static final String PAYLOAD = "payload";
  private static final String NOTIFICATION_ID = "notificationId";

  private MethodChannel channel;
  private Context context;

  @Override
  public void onAttachedToEngine(@NonNull FlutterPluginBinding binding) {
    context = binding.getApplicationContext();
    channel = new MethodChannel(binding.getBinaryMessenger(), "dev.aurachat/agent_shortcuts");
    channel.setMethodCallHandler(this);
  }

  @Override
  public void onDetachedFromEngine(@NonNull FlutterPluginBinding binding) {
    channel.setMethodCallHandler(null);
    channel = null;
  }

  @Override
  public void onMethodCall(@NonNull MethodCall call, @NonNull MethodChannel.Result result) {
    try {
      switch (call.method) {
        case "push":
          result.success(push(call));
          break;
        case "removeAll":
          ShortcutManagerCompat.removeLongLivedShortcuts(
              context,
              idsOf(
                  ShortcutManagerCompat.getShortcuts(
                      context,
                      ShortcutManagerCompat.FLAG_MATCH_DYNAMIC
                          | ShortcutManagerCompat.FLAG_MATCH_CACHED)));
          ShortcutManagerCompat.removeAllDynamicShortcuts(context);
          result.success(null);
          break;
        default:
          result.notImplemented();
      }
    } catch (RuntimeException e) {
      result.error("shortcut", e.getMessage(), null);
    }
  }

  private static java.util.List<String> idsOf(java.util.List<ShortcutInfoCompat> shortcuts) {
    java.util.List<String> ids = new java.util.ArrayList<>();
    for (ShortcutInfoCompat shortcut : shortcuts) ids.add(shortcut.getId());
    return ids;
  }

  private boolean push(MethodCall call) {
    String id = call.argument("id");
    String name = call.argument("name");
    String personKey = call.argument("personKey");
    byte[] icon = call.argument("icon");
    String payload = call.argument("payload");
    Integer notificationId = call.argument("notificationId");
    if (id == null || id.isEmpty() || name == null || name.isEmpty() || icon == null) return false;
    Bitmap bitmap = BitmapFactory.decodeByteArray(icon, 0, icon.length);
    if (bitmap == null) return false;
    IconCompat avatar = IconCompat.createWithBitmap(bitmap);
    Person person =
        new Person.Builder().setName(name).setKey(personKey).setIcon(avatar).setImportant(true).build();
    Intent intent = context.getPackageManager().getLaunchIntentForPackage(context.getPackageName());
    if (intent == null) return false;
    intent.setAction(SELECT_NOTIFICATION);
    intent.putExtra(PAYLOAD, payload);
    intent.putExtra(NOTIFICATION_ID, notificationId == null ? 0 : notificationId);
    ShortcutInfoCompat shortcut =
        new ShortcutInfoCompat.Builder(context, id)
            .setShortLabel(name)
            .setLongLived(true)
            .setPerson(person)
            .setIcon(avatar)
            .setIntent(intent)
            .build();
    return ShortcutManagerCompat.pushDynamicShortcut(context, shortcut);
  }
}
