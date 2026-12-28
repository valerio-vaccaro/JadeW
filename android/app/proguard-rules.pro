# The Rust library finds its methods by class name.
-keep class io.github.valerio_vaccaro.jadewallet.Native { native <methods>; }
# The USB drivers are created by reflection.
-keep class com.hoho.android.usbserial.driver.* { *; }
-dontobfuscate
