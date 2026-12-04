<template>
  <div class="multiTenant">
    <section class="developmentNotice" aria-labelledby="developmentTitle">
      <div class="noticeContent">
        <icon-barrier-block :size="36" aria-hidden="true" />
        <h3 id="developmentTitle">正在开发</h3>
        <p>多租户能力将在后续版本推出，敬请期待。</p>
      </div>
    </section>
  </div>
</template>

<style lang="scss" scoped>
.multiTenant {
  padding: 0 4px 8px;

  .developmentNotice {
    border: 1px solid var(--el-border-color-light);
    border-radius: var(--el-border-radius-base);
    background: var(--el-fill-color-extra-light);

    .noticeContent {
      display: flex;
      flex-direction: column;
      align-items: center;
      gap: 12px;
      padding: 28px 20px;
      text-align: center;

      > svg { color: var(--el-text-color-secondary); }

      h3 { margin: 0; color: var(--el-text-color-primary); font-size: 16px; }

      p { margin: 0; color: var(--el-text-color-regular); font-size: 13px; line-height: 1.7; }
    }
  }
}
</style>
