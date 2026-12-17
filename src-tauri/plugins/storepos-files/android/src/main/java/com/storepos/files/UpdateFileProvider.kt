// Store POS (Step 7, T7-14). Android's FileProvider under a name of our own, so
// the add-on's provider (cache/updates only, for the installer) is kept apart
// from the app's own FileProvider instead of being merged into it.
package com.storepos.files

import androidx.core.content.FileProvider

class UpdateFileProvider : FileProvider()
