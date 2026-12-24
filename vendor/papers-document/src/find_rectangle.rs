use crate::FindRectangle;

impl FindRectangle {
    #[inline]
    pub fn x1(&self) -> f64 {
        unsafe { (*self.as_ptr()).x1 }
    }

    #[inline]
    pub fn y1(&self) -> f64 {
        unsafe { (*self.as_ptr()).y1 }
    }

    #[inline]
    pub fn x2(&self) -> f64 {
        unsafe { (*self.as_ptr()).x2 }
    }

    #[inline]
    pub fn y2(&self) -> f64 {
        unsafe { (*self.as_ptr()).y2 }
    }

    /// Whether the match goes on in the next rectangle, on another line.
    #[inline]
    pub fn next_line(&self) -> bool {
        unsafe { (*self.as_ptr()).next_line != glib::ffi::GFALSE }
    }
}
