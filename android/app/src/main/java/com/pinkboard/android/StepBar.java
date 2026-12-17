package com.pinkboard.android;

import android.animation.ValueAnimator;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.Shader;
import android.graphics.Typeface;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.animation.LinearInterpolator;
import android.widget.LinearLayout;
import android.widget.TextView;

final class StepBar extends LinearLayout {
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Matrix offset = new Matrix();
    private final TextView step, percent;
    private final ValueAnimator sweep = ValueAnimator.ofFloat(0f, 1f);
    private final LinearGradient glint;
    private final float unit;
    private boolean visible;
    private int progress;

    StepBar(Context context) {
        super(context);
        unit = getResources().getDisplayMetrics().density;
        setWillNotDraw(false);
        setGravity(Gravity.CENTER_VERTICAL);
        setPadding((int)(10 * unit), (int)(4 * unit), (int)(10 * unit), (int)(4 * unit));
        setMinimumHeight((int)(26 * unit));
        step = label();
        percent = label();
        percent.setPadding((int)(8 * unit), 0, 0, 0);
        addView(step, new LayoutParams(0, LayoutParams.WRAP_CONTENT, 1));
        addView(percent);
        glint = new LinearGradient(0, 0, 65 * unit, 15 * unit,
                new int[]{Color.TRANSPARENT, 0x35FFFFFF, Color.TRANSPARENT}, null, Shader.TileMode.CLAMP);
        sweep.setInterpolator(new LinearInterpolator());
        sweep.setDuration(2700);
        sweep.setRepeatCount(ValueAnimator.INFINITE);
        sweep.addUpdateListener(animation -> invalidate());
    }

    private TextView label() {
        TextView label = new TextView(getContext());
        label.setSingleLine();
        label.setEllipsize(TextUtils.TruncateAt.END);
        label.setTextSize(12);
        label.setTextColor(Color.WHITE);
        label.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        return label;
    }

    void bind(Board task) {
        progress = task.progress;
        step.setText(task.step);
        step.setTooltipText(task.step.isEmpty() ? null : task.step);
        percent.setText(getResources().getString(R.string.percent, progress));
        animateIfNeeded();
        invalidate();
    }

    @Override public void onVisibilityAggregated(boolean isVisible) {
        super.onVisibilityAggregated(isVisible);
        visible = isVisible;
        animateIfNeeded();
    }

    private void animateIfNeeded() {
        if (visible && progress > 0 && progress < 100 && ValueAnimator.areAnimatorsEnabled()) {
            if (!sweep.isStarted()) sweep.start();
        } else {
            sweep.cancel();
        }
    }

    @Override protected void onDetachedFromWindow() {
        visible = false;
        sweep.cancel();
        super.onDetachedFromWindow();
    }

    @Override protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        float radius = getHeight() / 2f;
        float end = getWidth() * progress / 100f;
        paint.setColor(0xFF343840);
        canvas.drawRoundRect(0, 0, getWidth(), getHeight(), radius, radius, paint);
        if (end <= 0) return;
        paint.setColor(progress == 100 ? 0xFF16674F : 0xFF2353B5);
        canvas.drawRoundRect(0, 0, end, getHeight(), radius, radius, paint);
        if (sweep.isRunning()) {
            offset.setTranslate((end + 96 * unit) * sweep.getAnimatedFraction() - 82 * unit, 0);
            glint.setLocalMatrix(offset);
            paint.setShader(glint);
            canvas.drawRoundRect(0, 0, end, getHeight(), radius, radius, paint);
            paint.setShader(null);
        }
    }
}
