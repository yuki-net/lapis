package net.yukinet.lapis

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import net.yukinet.lapis.shared.platform.LapisAndroid

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        LapisAndroid.init(applicationContext)
        setContent {
            App()
        }
    }
}
