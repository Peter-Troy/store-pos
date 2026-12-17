# Tauri finds the plugin class and its @Command / @ActivityCallback methods by
# name at run time, so a release build must not rename or remove them.
-keep class com.storepos.files.** { *; }
